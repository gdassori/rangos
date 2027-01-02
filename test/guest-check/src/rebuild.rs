//! T11.19 (D11.10): a machine installed from the `/etc` repository of another one. test/rebuild.py
//! starts the machines and the git server; what is done in them, and every check, is here:
//!
//! - `rebuild-old <port>`, on the live medium with two blank disks: the first disk becomes the old
//!   machine, which is then changed inside its own root, as `ao` and an editor do. Its repository goes
//!   out as the bundle root makes there, and by a push to the git server, which wants a login;
//! - `rebuild-repositories <directory>`, beside the server: repositories made of it that must be
//!   refused. Everybody may read those;
//! - `rebuild-new <port>`, on the medium again: what must be refused; then the second disk is
//!   installed from the server, the first one is made blank and installed from the bundle, for which
//!   the old machine is not needed any more;
//! - `rebuild-start <name> <what rebuild-new said after KEEP>`, on each of the two at its first start.
//!
//! test/rebuild.py has put the passphrase, the password of the account, the certificate of the
//! server and its login below `TMP`. The clauses of the Done-check start "Done-check".
use crate::machine::{root, run, Ended, Machine};
use crate::terminal;
use crate::Report;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::os::unix::fs::{symlink, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

pub const OLD: &str = "/dev/vda"; // the extra disks come first on the medium (test/qemu.py)
pub const NEW: &str = "/dev/vdb";
const SIZE: u64 = 1536 << 20;
/// The opened disk.
const ROOT: &str = "/tmp/m";
/// What `rebuild-old` leaves for `rebuild-new`: the `/etc` of the old machine, and what is its own.
const OLD_ETC: &str = "/tmp/old-etc";
const STATE: &str = "/tmp/old-state";
const BUNDLE: &str = "/tmp/etc.bundle";
const ANSWERS: &str = "/tmp/new.toml";
const RULE: &str = "permit nopass :wheel as root cmd /usr/bin/uptime";
/// By this git would write a name of its own for `$Id$`.
const ATTRIBUTES: &str = "motd ident\n";
const MOTD: &str = "changed $Id$\n";
/// The package source of the repository `source`: a listener of this program, on the medium.
const SOURCE: &str = "127.0.0.1:8099";
/// Runs a command with the recovery key of an installation kept off the screen (F40).
const PRIVATE: &str = include_str!("../../private-install.sh");

pub fn read(path: impl AsRef<Path>) -> Result<String, String> {
    let path = path.as_ref();
    std::fs::read(path).map(|b| String::from_utf8_lossy(&b).into_owned()).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn write(path: impl AsRef<Path>, text: &str) -> Result<(), String> {
    let path = path.as_ref();
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// A new file that only root can read.
fn write_secret(path: &str, text: &str) -> Result<(), String> {
    let file = std::fs::File::options().write(true).create_new(true).mode(0o600).open(path);
    file.and_then(|mut f| f.write_all(text.as_bytes())).map_err(|e| format!("{path}: {e}"))
}

fn remove(path: impl AsRef<Path>) -> Result<(), String> {
    let path = path.as_ref();
    std::fs::remove_file(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// What is between `from` and the next `to`; all the rest if that does not follow.
pub fn between<'a>(text: &'a str, from: &str, to: &str) -> &'a str {
    let after = text.split_once(from).map_or("", |(_, after)| after);
    after.split_once(to).map_or(after, |(part, _)| part)
}

/// The lines of an answers file for the installer.
pub fn answers(disk: &str, hostname: &str) -> String {
    let name = disk.trim_start_matches("/dev/");
    format!("disk = \"{disk}\"\nconfirm_name = \"{name}\"\npassphrase_file = \"/tmp/pass\"\nhostname = \"{hostname}\"\nuser_password_file = \"/tmp/userpass\"\nserial_console = \"yes\"\n")
}

/// An installation that is to succeed, without a terminal.
pub fn install(argv: &[&str]) -> Result<Ended, String> {
    let script = format!("{PRIVATE}\nprivate_install \"$@\"");
    run(&[&["sh", "-c", &script, "sh"], argv].concat())
}

/// The disk opened at `ROOT`, until `shut`.
struct Opened;

impl Opened {
    fn open(disk: &str) -> Result<Opened, String> {
        root(&["cryptsetup", "luksOpen", "--key-file", "/tmp/pass", &format!("{disk}2"), "test"])?;
        std::fs::create_dir_all(ROOT).map_err(|e| format!("{ROOT}: {e}"))?;
        root(&["mount", "/dev/mapper/test", ROOT])?;
        root(&["mount", &format!("{disk}1"), &format!("{ROOT}/boot/efi")])?;
        root(&["mount", "--bind", "/dev", &format!("{ROOT}/dev")])?;
        root(&["mount", "-t", "proc", "proc", &format!("{ROOT}/proc")])?;
        Ok(Opened)
    }

    fn shut(self) -> Result<(), String> {
        root(&["sync"])?;
        for below in ["/proc", "/dev", "/boot/efi", ""] {
            root(&["umount", &format!("{ROOT}{below}")])?;
        }
        root(&["cryptsetup", "luksClose", "test"]).map(drop)
    }

    fn inside(&self, argv: &[&str]) -> Result<String, String> {
        root(&[&["chroot", ROOT], argv].concat())
    }

    fn git(&self, argv: &[&str]) -> Result<String, String> {
        self.inside(&[&["git", "-C", "/etc"], argv].concat())
    }
}

/// A file or a link of /etc.
#[derive(PartialEq, Debug)]
pub enum Entry {
    File { bytes: Vec<u8>, mode: u32, owner: (u32, u32) },
    Link(PathBuf),
}

/// Every file and link below `dir`, but for its `.git`.
pub fn entries(dir: &Path) -> Result<BTreeMap<String, Entry>, String> {
    let mut found = BTreeMap::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(at) = todo.pop() {
        let told = |e: std::io::Error| format!("{}: {e}", at.display());
        for entry in std::fs::read_dir(&at).map_err(told)? {
            let path = entry.map_err(told)?.path();
            let name = path.strip_prefix(dir).unwrap_or(&path).to_string_lossy().into_owned();
            let meta = path.symlink_metadata().map_err(told)?;
            if name == ".git" {
                continue;
            }
            if meta.is_dir() {
                todo.push(path);
            } else if meta.is_symlink() {
                found.insert(name, Entry::Link(path.read_link().map_err(told)?));
            } else if meta.is_file() {
                let bytes = std::fs::read(&path).map_err(told)?;
                found.insert(name, Entry::File { bytes, mode: meta.mode() & 0o7777, owner: (meta.uid(), meta.gid()) });
            }
        }
    }
    Ok(found)
}

/// What is not the same in two directories.
#[derive(Default, PartialEq, Debug)]
pub struct Differ {
    pub changed: BTreeSet<String>,
    pub added: BTreeSet<String>,
    pub removed: BTreeSet<String>,
}

pub fn differ(old: &BTreeMap<String, Entry>, new: &BTreeMap<String, Entry>) -> Differ {
    // The machine id, the SSH host keys (made at its first start) and the backups of the account
    // tools (X22).
    let other = |name: &&String| {
        let key = name.strip_prefix("ssh/ssh_host_").is_some_and(|k| k.trim_end_matches(".pub").ends_with("_key"));
        !(key || matches!(name.as_str(), "machine-id" | "shadow-"))
    };
    let names = |all: &BTreeMap<String, Entry>, but: &BTreeMap<String, Entry>| all.keys().filter(other).filter(|n| !but.contains_key(*n)).cloned().collect();
    Differ {
        changed: old.iter().filter(|(n, e)| new.get(*n).is_some_and(|new| new != *e)).map(|(n, _)| n).filter(other).cloned().collect(),
        added: names(new, old),
        removed: names(old, new),
    }
}

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|n| n.to_string()).collect()
}

/// The name of the product, which the medium has in its os-release.
pub fn product() -> Result<String, String> {
    Ok(between(&format!("\n{}", read("/etc/os-release")?), "\nID=", "\n").trim_matches('"').to_string())
}

fn checksum(path: &str) -> Result<String, String> {
    Ok(root(&["sha256sum", path])?.split(' ').next().unwrap_or_default().to_string())
}

/// What is the old machine's own, and where its repository stands.
#[derive(PartialEq, Debug)]
struct State {
    commit: String,
    count: u32,
    /// The checksum of its world.lock.
    lock: String,
    /// The UUIDs of its disk, its machine id and its SSH host key.
    own: Vec<String>,
}

impl State {
    fn line(&self) -> String {
        format!("{} {} {} {}", self.commit, self.count, self.lock, self.own.join(","))
    }

    fn of(words: &[&str]) -> Result<State, String> {
        let [commit, count, lock, own] = words else { return Err(format!("not what the old machine had: {words:?}")) };
        Ok(State { commit: commit.to_string(), count: count.parse().map_err(|_| "no count")?, lock: lock.to_string(), own: own.split(',').map(String::from).collect() })
    }
}

/// The UUIDs that an fstab names.
fn uuids(fstab: &str) -> Vec<String> {
    fstab.split_whitespace().filter_map(|w| w.strip_prefix("UUID=")).map(String::from).collect()
}

/// The second word: the key itself, in a public key of SSH.
fn key(line: &str) -> String {
    line.split_whitespace().nth(1).unwrap_or_default().into()
}

fn home(account: &str) -> Result<(u32, u32, u32), String> {
    let meta = std::fs::metadata(format!("{ROOT}/home/{account}")).map_err(|e| format!("the home: {e}"))?;
    Ok((meta.mode() & 0o7777, meta.uid(), meta.gid()))
}

pub fn blank(disk: &str) -> Result<bool, String> {
    let mut from = std::fs::File::open(disk).map_err(|e| format!("{disk}: {e}"))?;
    let mut part = vec![0; 1 << 20];
    let mut size = 0;
    loop {
        match from.read(&mut part).map_err(|e| format!("{disk}: {e}"))? {
            0 => return Ok(size == SIZE),
            n if part[..n].iter().any(|b| *b != 0) => return Ok(false),
            n => size += n as u64,
        }
    }
}

/// Makes a disk blank again.
pub fn erase(disk: &str) -> Result<(), String> {
    let mut to = std::fs::File::options().write(true).open(disk).map_err(|e| format!("{disk}: {e}"))?;
    std::io::copy(&mut std::io::repeat(0).take(SIZE), &mut to).and_then(|_| to.sync_all()).map_err(|e| format!("{disk}: {e}"))?;
    drop(to);
    if blank(disk)? { Ok(()) } else { Err(format!("{disk} is not blank")) }
}

// --- the old machine -----------------------------------------------------------------------------

pub fn old(m: &Machine, report: &mut Report, more: &[&str]) -> Result<(), String> {
    let &[port] = more else { return Err("rebuild-old <port>".into()) };
    let size = |disk: &str| read(format!("/sys/block/{}/size", disk.trim_start_matches("/dev/"))).map(|s| s.trim().parse::<u64>().unwrap_or(0) * 512);
    let sizes = [size(OLD)?, size(NEW)?];
    report.check("the medium has two blank disks", sizes == [SIZE, SIZE] && blank(OLD)? && blank(NEW)?, &format!("{sizes:?}"));
    if !m.until(60.0, || std::net::TcpStream::connect(format!("10.0.2.2:{port}")).is_ok()) {
        return Err("the git server cannot be reached".into());
    }
    let trusted = "/etc/ssl/certs/ca-certificates.crt";
    write(trusted, &format!("{}{}", read(trusted)?, read("/tmp/server.crt")?))?;

    write("/tmp/old.toml", &format!("{}user = \"{}\"\n", answers(OLD, "old"), m.account))?;
    let installed = install(&["installer", "run", "--answers", "/tmp/old.toml"])?;
    report.check("the old machine is installed", installed.code == Some(0), &installed.told());
    if installed.code != Some(0) {
        return Ok(());
    }
    let disk = Opened::open(OLD)?;
    let etc = format!("{ROOT}/etc");
    let resolv = format!("{etc}/resolv.conf");
    std::fs::copy("/etc/resolv.conf", &resolv).map_err(|e| format!("{resolv}: {e}"))?;
    let ao = "/usr/libexec/os/ao-priv";
    disk.inside(&[ao, "add", "jq", "openssh-server"])?;
    // `age` is of the installer's own packages, and this machine does without it.
    disk.inside(&[ao, "rm", "age"])?;
    disk.inside(&["ssh-keygen", "-A"])?;
    disk.inside(&["dbus-uuidgen", "--ensure=/etc/machine-id"])?;
    symlink("/etc/init.d/sshd", format!("{etc}/runlevels/default/sshd")).map_err(|e| format!("sshd: {e}"))?;
    write(format!("{etc}/doas.d/30-uptime.conf"), &format!("{RULE}\n"))?;
    disk.inside(&["adduser", "-D", "-s", "/bin/sh", "visitor"])?;
    write(format!("{etc}/.gitattributes"), ATTRIBUTES)?;
    write(format!("{etc}/motd"), MOTD)?;
    write_secret(&format!("{etc}/app.conf"), "mine\n")?;
    remove(format!("{etc}/securetty"))?;
    disk.git(&["add", "-A"])?;
    disk.git(&["commit", "-q", "-m", "changed by hand"])?;

    let bundle = Command::new("chroot").args([ROOT, ao, "etc-bundle"]).stdin(Stdio::null()).stderr(Stdio::piped()).stdout(std::fs::File::create(BUNDLE).map_err(|e| format!("{BUNDLE}: {e}"))?).output().map_err(|e| e.to_string())?;
    let (login, certificate) = (format!("{ROOT}/tmp/login"), format!("{ROOT}/tmp/server.crt"));
    write_secret(&login, &format!("username=me\npassword={}\n", read("/tmp/needle")?.trim()))?;
    write(&certificate, &read("/tmp/server.crt")?)?;
    let sent = disk.git(&["-c", "http.sslCAInfo=/tmp/server.crt", "-c", "credential.helper=!f() { cat /tmp/login; }; f", "push", "-q", &format!("https://10.0.2.2:{port}/system.git"), "HEAD:refs/heads/main"]);
    remove(&login)?;
    remove(&certificate)?;
    remove(&resolv)?;

    let lock = read(format!("{etc}/apk/world.lock"))?;
    let has = |package: &str| lock.lines().any(|l| l.starts_with(&format!("{package}=")));
    report.check(
        "and changed: packages added and taken away, files changed, added and removed, a second account, a service, a rule for doas",
        bundle.status.success() && sent.is_ok() && has("jq") && !has("age"),
        &format!("{}\n{sent:?}\n{lock}", String::from_utf8_lossy(&bundle.stderr)),
    );
    let mut own = uuids(&read(format!("{etc}/fstab"))?);
    own.push(read(format!("{etc}/machine-id"))?.trim().into());
    own.push(key(&read(format!("{etc}/ssh/ssh_host_ed25519_key.pub"))?));
    let state = State {
        commit: disk.git(&["rev-parse", "HEAD"])?.trim().into(),
        count: disk.git(&["rev-list", "--count", "HEAD"])?.trim().parse().map_err(|_| "no count of commits")?,
        lock: checksum(&format!("{etc}/apk/world.lock"))?,
        own,
    };
    write(STATE, &format!("{}\n{:?}\n", state.line(), home(&m.account)?))?;
    root(&["cp", "-a", &etc, OLD_ETC])?;
    disk.shut()
}

// --- the repositories that must be refused ---------------------------------------------------------

/// A copy of the repository `system`, and the index of what its next commit has.
struct Repository {
    dir: PathBuf,
    index: PathBuf,
}

impl Repository {
    fn copy(all: &Path, name: &str) -> Result<Repository, String> {
        let dir = all.join(format!("open-{name}.git"));
        root(&["cp", "-R", &all.join("system.git").to_string_lossy(), &dir.to_string_lossy()])?;
        let r = Repository { index: all.join(format!("{name}.index")), dir };
        r.git(&["read-tree", "main"], None)?;
        Ok(r)
    }

    fn git(&self, args: &[&str], stdin: Option<&str>) -> Result<String, String> {
        let mut git = Command::new("git");
        git.args(args).env("GIT_DIR", &self.dir).env("GIT_INDEX_FILE", &self.index).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        for who in ["AUTHOR", "COMMITTER"] {
            git.env(format!("GIT_{who}_NAME"), "x").env(format!("GIT_{who}_EMAIL"), "x");
        }
        let mut child = git.spawn().map_err(|e| format!("git: {e}"))?;
        let given = child.stdin.take().map(|mut to| to.write_all(stdin.unwrap_or_default().as_bytes()));
        let out = child.wait_with_output().map_err(|e| format!("git: {e}"))?;
        given.transpose().map_err(|e| format!("git: {e}"))?;
        if out.status.success() { Ok(String::from_utf8_lossy(&out.stdout).into_owned()) } else { Err(format!("git {args:?}: {}", String::from_utf8_lossy(&out.stderr))) }
    }

    /// A file, or where a link leads, at that path; what is in the way of it goes.
    fn put(&self, mode: &str, path: &str, content: &str) -> Result<(), String> {
        let object = self.git(&["hash-object", "-w", "--stdin"], Some(content))?;
        self.git(&["update-index", "--add", "--replace", "--cacheinfo", &format!("{mode},{},{path}", object.trim())], None).map(drop)
    }

    fn commit(&self) -> Result<(), String> {
        let tree = self.git(&["write-tree"], None)?;
        let commit = self.git(&["commit-tree", "-p", "main", "-m", "made", tree.trim()], None)?;
        self.git(&["update-ref", "refs/heads/main", commit.trim()], None).map(drop)
    }
}

/// The lock with another version of one package.
fn other_version(lock: &str, package: &str, version: &str) -> String {
    let start = format!("{package}=");
    lock.lines().map(|l| match l.strip_prefix(&start) {
        Some(rest) => format!("{start}{version}{}\n", rest.find(' ').map_or("", |at| &rest[at..])),
        None => format!("{l}\n"),
    }).collect()
}

/// The world, or its lock, without the package of the time zones.
fn no_zones(text: &str) -> String {
    text.lines().filter(|l| !l.starts_with("tzdata")).map(|l| match l.strip_prefix("# world:") {
        Some(words) => format!("# world:{}\n", words.split(' ').filter(|w| *w != "tzdata").collect::<Vec<_>>().join(" ")),
        None => format!("{l}\n"),
    }).collect()
}

pub fn repositories(report: &mut Report, more: &[&str]) -> Result<(), String> {
    let &[dir] = more else { return Err("rebuild-repositories <directory>".into()) };
    let all = Path::new(dir);
    let kinds = Repository::copy(all, "kinds")?;
    let main = kinds.git(&["rev-parse", "main"], None)?;
    kinds.git(&["update-index", "--add", "--cacheinfo", &format!("160000,{},mod", main.trim())], None)?;
    kinds.put("120000", "hostname", "/tmp/x")?;
    kinds.put("120000", "periodic", "/etc/x")?;
    kinds.commit()?;
    let secret = Repository::copy(all, "secret")?;
    secret.put("100644", "shadow", "root:x:1::::::\n")?;
    secret.commit()?;
    secret.git(&["read-tree", "main~1"], None)?;
    secret.commit()?;
    let key = Repository::copy(all, "key")?;
    key.put("100644", "apk/keys/other.rsa.pub", "other\n")?;
    key.commit()?;
    // One in which git would take away what the installer has written, when the disk is erased already.
    let places = Repository::copy(all, "places")?;
    places.put("100644", "fstab/x", "x\n")?;
    places.put("100644", "iwd", "x\n")?;
    places.commit()?;
    let gone = Repository::copy(all, "gone")?;
    let lock = gone.git(&["show", "main:apk/world.lock"], None)?;
    gone.put("100644", "apk/world.lock", &other_version(&lock, "jq", "0.1-r0"))?;
    gone.commit()?;
    // With a key and a source of packages of its own; the lock keeps it from being installed.
    let source = Repository::copy(all, "source")?;
    source.put("100644", "apk/world.lock", &other_version(&lock, "jq", "0.1-r0"))?;
    source.put("100644", "apk/keys/other.rsa.pub", "other\n")?;
    source.put("100644", "apk/repositories", &format!("{}http://{SOURCE}/main\n", source.git(&["show", "main:apk/repositories"], None)?))?;
    source.commit()?;
    let zones = Repository::copy(all, "nozones")?;
    for name in ["apk/world", "apk/world.lock"] {
        let text = zones.git(&["show", &format!("main:{name}")], None)?;
        zones.put("100644", name, &no_zones(&text))?;
    }
    zones.commit()?;
    report.check("the repositories that must be refused are made", true, "");
    Ok(())
}

// --- the new machines ------------------------------------------------------------------------------

/// Everything that the commands of `rebuild-new` have printed, to look for the login in it.
struct Heard {
    needle: String,
    text: String,
}

impl Heard {
    fn of(&mut self, ended: Ended) -> Ended {
        self.text += &ended.said;
        ended
    }
}

/// An installation that must be refused: its options, and what it says.
struct Refusal<'a> {
    what: &'a str,
    options: Vec<String>,
    says: Vec<&'a str>,
}

fn refusals<'a>(url: &str, commit: &'a str) -> Vec<Refusal<'a>> {
    let open = |name: &str| format!("{url}/open-{name}.git");
    let of = |what, options: &[&str], says: &[&'a str]| Refusal { what, options: options.iter().map(|o| o.to_string()).collect(), says: says.to_vec() };
    vec![
        of("another commit than the one that was looked at", &["--from", BUNDLE, "--from-commit", &"0".repeat(40)], &["not the 0000", commit]),
        of("a submodule and links where the installation writes or the review looks, by name", &["--from", &open("kinds")], &["periodic is a link", "mod is a repository of its own", "hostname is a link"]),
        of("Done-check: a repository with a secret in an old commit, by name", &["--from", &open("secret")], &["shadow: "]),
        of("a key only the repository brings, until the person allows it", &["--from", &open("key")], &["other.rsa.pub, NOT a key of this medium", "from_keys"]),
        of("a directory in place of fstab and a file in place of iwd, by name", &["--from", &open("places")], &["fstab is a directory, where an /etc has a file", "iwd is a file, where an /etc has a directory"]),
        of("without a yes the newest versions instead, and it says that it is not the same world.lock", &["--from", &open("gone"), "--from-packages", "newest"], &["this will NOT be the world.lock", "from_commit = "]),
        of("a wrong login, by the server, and git asks nothing", &["--from", &format!("{url}/system.git"), "--from-login-file", "/tmp/no-login"], &["Authentication failed"]),
        of("the answer desktop beside a repository, which says it itself", &["--from", BUNDLE, "--desktop", "yes"], &["desktop does not go with --from"]),
    ]
}

/// The review of the old machine's repository: what is in it that no fresh installation has.
fn review(report: &mut Report, look: &str) {
    let new = between(look, "  NEW there:", "  NOT compared:");
    let mut named: Vec<&str> = new.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    named.sort_unstable();
    let rule = format!("a rule in doas.d/30-uptime.conf: {RULE}");
    report.check(
        "the review names what decides who is root and is not in a fresh installation, and nothing else",
        named == [rule.as_str(), "a second account that can log in: visitor (it gets no password here)", "a service that starts: default/sshd"],
        look,
    );
    let rest = look.split_once("  NOT compared:").map_or("", |(_, rest)| rest);
    report.check("and says what it does not look at", rest.contains("IN scripts and settings") && !look.contains("as in a fresh installation"), look);
    // Behind the name of a directory stands how many files it has.
    let counted = |w: &&str| !w.strip_prefix('(').and_then(|w| w.strip_suffix(')')).is_some_and(|n| n.parse::<u32>().is_ok());
    let names: Vec<&str> = between(look, "(without the desktop) does not have: ", "\n").split_whitespace().filter(counted).collect();
    report.check(
        "and names every file that a fresh installation does not have, and no other (its files are in cli/data/fresh/files)",
        names.join(" ") == ".gitattributes app.conf conf.d/sshd doas.d/30-uptime.conf init.d/sshd runlevels/default/sshd -> /etc/init.d/sshd ssh/",
        look,
    );
    let changed = look.split_once("changed since its first commit").map_or("", |(_, rest)| rest);
    report.check("and the files that changed since the first commit", ["app.conf", "motd", "securetty", "apk/world.lock"].iter().all(|f| changed.contains(&format!(" {f}"))), look);
}

fn refuses(report: &mut Report, heard: &mut Heard, url: &str, commit: &str) -> Result<(), String> {
    write(ANSWERS, &answers(NEW, "new"))?;
    let mut run = |options: &[&str]| run(&[&["installer", "run", "--answers", ANSWERS], options].concat()).map(|e| heard.of(e));
    let look = run(&["--from", BUNDLE])?;
    print!("{}", look.said.lines().map(|l| format!("  | {l}\n")).collect::<String>());
    report.check(
        "a bundle without a yes: nothing is installed, and the id is there to say yes with",
        look.code == Some(1) && look.said.contains(&format!("from_commit = \"{commit}\"")) && look.said.contains("refusing before touching the disk"),
        &look.told(),
    );
    review(report, &look.said);
    for r in refusals(url, commit) {
        let options: Vec<&str> = r.options.iter().map(String::as_str).collect();
        let ended = run(&options)?;
        report.check(&format!("refused: {}", r.what), ended.code == Some(1) && r.says.iter().all(|s| ended.said.contains(s)), &ended.told());
    }
    // The id of the commit is in what the first answer says.
    let gone = format!("{url}/open-gone.git");
    let id = the_commit(&run(&["--from", &gone])?.said);
    let ended = run(&["--from", &gone, "--from-commit", &id])?;
    report.check("refused: a version that is gone from the mirror, by name", ended.code == Some(1) && ended.said.contains("gone: jq-0.1-r0") && ended.said.contains("from_packages"), &ended.told());
    let ended = run(&["--from", &format!("{url}/open-nozones.git"), "--timezone", "Europe/Rome"])?;
    let added = between(&ended.said, "the other one did not have:", "\n").split_whitespace().any(|w| w == "tzdata");
    report.check(
        "a time zone for a repository without the package of them: it is added, and that is said before the question",
        ended.code == Some(1) && added && ended.said.contains("from_commit = "),
        &ended.told(),
    );
    let ended = run(&["--from", "https://me:not-shown@10.0.2.2/system.git"])?;
    report.check("an address with a login in it is refused and not repeated", ended.code == Some(1) && !ended.said.contains("not-shown") && ended.said.contains("login in it"), &ended.told().replace("not-shown", "***"));
    report.check("after all of that nothing is written on the disk", blank(NEW)?, "");
    let left = names_in("/tmp", |n| n.starts_with("tmp."))?;
    report.check("and nothing is left in memory", left.is_empty(), &left.join("\n"));

    // At the terminal: git asks for the login, the installer for a yes. "y" is none.
    let needle = heard.needle.clone();
    let asks = [("Username for ", "me"), ("Password for ", needle.as_str()), ("Type yes: ", "y")];
    let ended = heard.of(terminal::talk(&["installer", "run", "--answers", ANSWERS, "--from", &format!("{url}/system.git")], &asks)?);
    report.check(
        "at the terminal git asks for the login, and only a yes erases the disk",
        ended.code == Some(1) && ended.said.contains(&format!("its last commit: {commit}")) && ended.said.contains("that was no yes") && blank(NEW)?,
        &ended.told().replace(&heard.needle, "***"),
    );
    not_before_the_yes(report, heard, url)
}

/// The id that a refused installation gives to say yes with.
fn the_commit(said: &str) -> String {
    between(said, "from_commit = \"", "\"").to_string()
}

/// The keys and the sources of packages of a repository are used after the yes, and not before it:
/// root's apk would read there what whoever wrote the repository has put there.
fn not_before_the_yes(report: &mut Report, heard: &mut Heard, url: &str) -> Result<(), String> {
    let listener = std::net::TcpListener::bind(SOURCE).map_err(|e| format!("{SOURCE}: {e}"))?;
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = asked.clone();
    // It answers nothing. The thread ends with this program.
    std::thread::spawn(move || {
        for _ in listener.incoming() {
            count.fetch_add(1, Ordering::SeqCst);
        }
    });
    let source = format!("{url}/open-source.git");
    let argv = ["installer", "run", "--answers", ANSWERS, "--from", &source, "--from-keys", "yes"];
    let no = heard.of(terminal::talk(&argv, &[("Type yes: ", "no")])?);
    let before = asked.load(Ordering::SeqCst);
    let shown = no.said.contains(&format!("a source of packages: http://{SOURCE}/main")) && no.said.contains("other.rsa.pub, NOT a key of this medium");
    report.check("the source of packages of a repository is shown, and after a no nobody has asked it for anything", no.code == Some(1) && shown && no.said.contains("that was no yes") && before == 0, &format!("asked {before} times\n{}", no.told()));
    let id = the_commit(&heard.of(run(&argv)?).said);
    let without = asked.load(Ordering::SeqCst);
    report.check("nor without a terminal, where the id is there to say yes with", id.len() == 40 && without == 0, &format!("asked {without} times; the id: {id:?}"));
    let yes = heard.of(run(&[&argv[..], &["--from-commit", &id]].concat())?);
    let after = asked.load(Ordering::SeqCst);
    report.check("with the yes it is asked (so the two above would have seen it), and a lock that is gone is refused", yes.code == Some(1) && after > 0 && yes.said.contains("gone: jq-0.1-r0") && blank(NEW)?, &format!("asked {after} times\n{}", yes.told()));
    Ok(())
}

fn names_in(dir: &str, which: impl Fn(&str) -> bool) -> Result<Vec<String>, String> {
    let all = std::fs::read_dir(dir).map_err(|e| format!("{dir}: {e}"))?;
    Ok(all.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| which(n)).collect())
}

/// The packages of a lock whose file is not among those of apk's cache. Such a file has the name and
/// the version of the package, then a part of its checksum.
fn not_kept(lock: &str, files: &[String]) -> Vec<String> {
    let packages = lock.lines().filter(|l| !l.starts_with('#')).filter_map(|l| l.split(' ').next()).map(|p| p.replacen('=', "-", 1));
    packages.filter(|p| !files.iter().any(|f| f.strip_prefix(p.as_str()).is_some_and(|rest| rest.starts_with('.') && rest.ends_with(".apk")))).collect()
}

/// The opened new machine against the old one; `more`: what it has besides.
fn the_same(report: &mut Report, said: &str, more: &[&str]) -> Result<(), String> {
    let (old, new) = (entries(Path::new(OLD_ETC))?, entries(Path::new(&format!("{ROOT}/etc")))?);
    let lock = "apk/world.lock";
    report.check("Done-check: the same world.lock, and the installer says so", old.contains_key(lock) && old.get(lock) == new.get(lock) && said.contains("world.lock: the same as in the repository"), said);
    let found = differ(&old, &new);
    let mut changed = set(&["fstab", "hostname", "kernel/cmdline", "shadow", "app.conf"]);
    let product = product()?;
    for role in ["PK", "KEK", "db"] {
        changed.extend(["key", "crt"].map(|part| format!("{product}/secrets/{role}.{part}")));
    }
    let want = Differ { changed, added: set(more), removed: BTreeSet::new() };
    report.check("Done-check: the same /etc, file by file with modes and owners, but for what is this machine's own", found == want, &format!("{found:?}\nexpected: {want:?}"));
    let (text, kept) = (read(format!("{ROOT}/etc/{lock}"))?, names_in(&format!("{ROOT}/var/cache/apk"), |_| true)?);
    let missing = not_kept(&text, &kept);
    report.check("T05.12: the file of every package is kept for a rang rollback without a network", text.lines().count() > 100 && missing.is_empty(), &missing.join("\n"));
    Ok(())
}

/// How many processes have it in their arguments or their environment.
fn has_it(needle: &str) -> usize {
    let Ok(all) = std::fs::read_dir("/proc") else { return 0 };
    let has = |path: PathBuf| std::fs::read(path).is_ok_and(|b| contains(&b, needle.as_bytes()));
    all.flatten().filter(|p| has(p.path().join("cmdline")) || has(p.path().join("environ"))).count()
}

fn contains(all: &[u8], part: &[u8]) -> bool {
    all.windows(part.len()).any(|w| w == part)
}

/// Whether the needle is anywhere on a disk, also over the edge of what is read at once.
fn on_disk(disk: &str, needle: &[u8]) -> Result<bool, String> {
    let from = std::fs::File::open(disk).map_err(|e| format!("{disk}: {e}"))?;
    let mut all = Vec::new();
    loop {
        let keep = all.len().min(needle.len() - 1);
        all.drain(..all.len() - keep);
        let n = (&from).take(1 << 20).read_to_end(&mut all).map_err(|e| format!("{disk}: {e}"))?;
        if n == 0 {
            return Ok(false);
        }
        // The first byte is looked for first: there are 1.5 GiB of them.
        let mut at = 0;
        while let Some(next) = all[at..].iter().position(|b| *b == needle[0]) {
            at += next;
            if all[at..].starts_with(needle) {
                return Ok(true);
            }
            at += 1;
        }
    }
}

fn from_the_server(m: &Machine, report: &mut Report, heard: &mut Heard, url: &str, commit: &str, home_before: &str) -> Result<bool, String> {
    let mut one = Command::new("sh").args(["-c", "sleep 5; :", &heard.needle]).spawn().map_err(|e| e.to_string())?;
    let sees = m.until(4.0, || has_it(&heard.needle) > 0);
    let _ = one.kill();
    let _ = one.wait();
    let over = AtomicBool::new(false);
    let (ended, seen, looks) = std::thread::scope(|s| {
        let watch = s.spawn(|| {
            let (mut seen, mut looks) = (0, 0);
            while !over.load(Ordering::SeqCst) {
                seen += has_it(&heard.needle);
                looks += 1;
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            (seen, looks)
        });
        let ended = install(&["installer", "run", "--answers", ANSWERS, "--from", &format!("{url}/system.git"), "--from-commit", commit, "--from-login-file", "/tmp/login"]);
        over.store(true, Ordering::SeqCst);
        let (seen, looks) = watch.join().unwrap_or((1, 0));
        (ended, seen, looks)
    });
    let ended = heard.of(ended?);
    print!("{}", ended.said.lines().filter(|l| !l.starts_with('(')).map(|l| format!("  | {l}\n")).collect::<String>());
    report.check("Done-check: installer run --from <git url> on a blank disk ends well", ended.code == Some(0), &ended.told());
    if ended.code != Some(0) {
        return Ok(false);
    }
    let disk = Opened::open(NEW)?;
    the_same(report, &ended.said, &[])?;
    let app = std::fs::metadata(format!("{ROOT}/etc/app.conf")).map_err(|e| format!("app.conf: {e}"))?;
    let named = between(&ended.said, "only in the repository: ", "\n").contains("app.conf");
    report.check("a file whose mode git does not keep is the same, readable by all, and named", (app.mode() & 0o7777, app.uid(), app.gid()) == (0o644, 0, 0) && named && read(format!("{ROOT}/etc/app.conf"))? == "mine\n", &format!("{app:?}\n{}", ended.said));
    report.check("a .gitattributes of the repository changes no byte of a file", read(format!("{ROOT}/etc/motd"))? == MOTD && read(format!("{ROOT}/etc/.gitattributes"))? == ATTRIBUTES, "");
    let now = format!("{:?}", home(&m.account)?);
    report.check("the home is made as on the old machine", now == home_before, &format!("{now}, and there {home_before}"));
    let shadow = read(format!("{ROOT}/etc/shadow"))?;
    let with: Vec<&str> = shadow.lines().filter_map(|l| l.split_once(':')).filter(|(_, hash)| !hash.starts_with(['!', '*'])).map(|(name, _)| name).collect();
    report.check("only the account of the person has a password", with == [m.account.as_str()], &format!("{with:?}"));
    report.check("the login is in no arguments and no environment of a process (one put there is seen)", sees && seen == 0 && looks > 1, &format!("control: {sees}; seen {seen} times in {looks}"));
    report.check("nor in what the installer prints, nor on the new disk", !ended.said.contains(&heard.needle) && !on_disk("/dev/mapper/test", heard.needle.as_bytes())?, "");
    let left = [names_in(ROOT, |n| n.contains("rebuild"))?, names_in("/tmp", |n| n.starts_with("tmp."))?].concat();
    report.check("nothing of the work is left, on the disk or in memory", left.is_empty(), &left.join("\n"));
    disk.shut()?;
    Ok(true)
}

/// By the other name of the command, with the bundle as the only source of /etc, and a time zone.
fn from_the_bundle(report: &mut Report, heard: &mut Heard, commit: &str) -> Result<bool, String> {
    erase(OLD)?;
    write("/tmp/bundled.toml", &format!("{}from = \"{BUNDLE}\"\nfrom_commit = \"{commit}\"\ntimezone = \"Europe/Rome\"\n", answers(OLD, "bundled")))?;
    let ended = heard.of(install(&["rang", "rebuild", "--answers", "/tmp/bundled.toml"])?);
    print!("{}", ended.said.lines().filter(|l| !l.starts_with('(')).map(|l| format!("  | {l}\n")).collect::<String>());
    report.check("Done-check: rang rebuild with the bundle of the old machine, on a disk that is blank, ends well", ended.code == Some(0), &ended.told());
    if ended.code != Some(0) {
        return Ok(false);
    }
    let disk = Opened::open(OLD)?;
    the_same(report, &ended.said, &["localtime", "timezone"])?;
    disk.shut()?;
    Ok(true)
}

pub fn new(m: &Machine, report: &mut Report, more: &[&str]) -> Result<(), String> {
    let &[port] = more else { return Err("rebuild-new <port>".into()) };
    let url = format!("https://10.0.2.2:{port}");
    let text = read(STATE)?;
    let (line, home) = text.trim_end().split_once('\n').ok_or("no state of the old machine")?;
    let state = State::of(&line.split(' ').collect::<Vec<_>>())?;
    let mut heard = Heard { needle: read("/tmp/needle")?.trim().into(), text: String::new() };
    if heard.needle.len() < 16 {
        return Err("no login to look for".into());
    }
    refuses(report, &mut heard, &url, &state.commit)?;
    let first = from_the_server(m, report, &mut heard, &url, &state.commit, home)?;
    let second = from_the_bundle(report, &mut heard, &state.commit)?;
    report.check("the login of the server is in nothing that was printed", !heard.text.contains(&heard.needle), "");
    if first && second {
        println!("KEEP: {line}");
    }
    Ok(())
}

// --- the first start of each -------------------------------------------------------------------------

/// The UUIDs that blkid finds, those of partitions aside.
fn found_uuids(blkid: &str) -> BTreeSet<String> {
    blkid.split(" UUID=\"").skip(1).filter_map(|r| r.split('"').next()).map(String::from).collect()
}

pub fn start(m: &Machine, report: &mut Report, more: &[&str]) -> Result<(), String> {
    let (name, old) = more.split_first().ok_or("rebuild-start <name> <state>")?;
    let old = State::of(old)?;
    let zone = *name == "bundled";
    let git = |args: &[&str]| root(&[&["git", "-C", "/etc"], args].concat());
    // By root: nothing is left out.
    let diff = run(&["rang", "diff"])?;
    report.check("Done-check: rang diff is clean on the first start", diff.code == Some(0) && diff.said.is_empty(), &diff.told());
    report.check("Done-check: the world.lock is still that of the old machine", checksum("/etc/apk/world.lock")? == old.lock, "");
    let hostname = read("/proc/sys/kernel/hostname")?;
    report.check("Done-check: the name that was asked for", hostname.trim() == *name, &hostname);
    let (clock, zone_file) = (root(&["date", "+%Z"])?, read("/etc/timezone").unwrap_or_default());
    report.check(
        if zone { "its clock has the time zone that was given" } else { "its clock is that of the old machine, UTC" },
        if zone { ["CET", "CEST"].contains(&clock.trim()) && zone_file.trim() == "Europe/Rome" } else { clock.trim() == "UTC" && zone_file.is_empty() },
        &format!("{clock}{zone_file}"),
    );
    let public = "/etc/ssh/ssh_host_ed25519_key.pub";
    m.until(30.0, || std::fs::metadata(public).is_ok_and(|f| f.len() > 0));
    let named = uuids(&read("/etc/fstab")?);
    let real = found_uuids(&root(&["blkid"])?);
    report.check("Done-check: new UUIDs, those of this disk", named.len() == 2 && named.iter().all(|u| real.contains(u) && !old.own.contains(u)), &format!("{named:?}\n{real:?}"));
    let ids = [read("/etc/machine-id")?.trim().to_string(), key(&read(public)?)];
    report.check("Done-check: a new machine id and new SSH host keys", ids.iter().all(|i| i.len() >= 32 && !old.own.contains(i)), &format!("{ids:?}"));
    let count = git(&["rev-list", "--count", "HEAD"])?;
    let changed = git(&["diff", "--name-only", &old.commit, "HEAD"])?;
    let status = git(&["status", "--porcelain"])?;
    let mut own = vec!["fstab", "hostname", "kernel/cmdline"];
    if zone {
        own.extend(["localtime", "timezone"]);
    }
    report.check(
        "the history of the old machine, and one commit with what is this machine's own",
        count.trim() == (old.count + 1).to_string() && changed.lines().collect::<Vec<_>>() == own && status.is_empty(),
        &format!("{count}{changed}{status}"),
    );
    let jq = run(&["jq", "-n", "1"])?;
    let rule = m.end(m.start("doas -n /usr/bin/uptime")?, 20.0)?;
    let age = run(&["age", "--version"]).is_ok();
    let securetty = Path::new("/etc/securetty").exists();
    report.check(
        "the package, the rule for doas and the files of the old machine are there, and what it did without is not",
        jq.said.trim() == "1" && rule.code == Some(0) && !age && read("/etc/motd")? == MOTD && !securetty,
        &format!("{}\n{}\nage: {age}, securetty: {securetty}", jq.told(), rule.told()),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_of_a_text_ends_where_it_says_or_at_the_end() {
        assert_eq!(between("a NEW: b END c", "NEW:", "END"), " b ");
        assert_eq!(between("a NEW: b", "NEW:", "END"), " b");
        assert_eq!(between("a", "NEW:", "END"), "");
    }

    fn file(text: &str, mode: u32) -> Entry {
        Entry::File { bytes: text.into(), mode, owner: (0, 0) }
    }

    fn etc(entries: Vec<(&str, Entry)>) -> BTreeMap<String, Entry> {
        entries.into_iter().map(|(n, e)| (n.to_string(), e)).collect()
    }

    #[test]
    fn a_file_differs_by_its_bytes_its_mode_and_its_owner() {
        let old = || etc(vec![("same", file("x", 0o644)), ("bytes", file("x", 0o644)), ("mode", file("x", 0o644)), ("gone", file("x", 0o644)), ("link", Entry::Link("a".into())), ("machine-id", file("1", 0o444)), ("ssh/ssh_host_rsa_key.pub", file("1", 0o644)), ("ssh/ssh_host_rsa_key.old", file("1", 0o644))]);
        assert_eq!(differ(&old(), &old()), Differ::default());
        let mut new = old();
        new.insert("bytes".into(), file("y", 0o644));
        new.insert("mode".into(), file("x", 0o600));
        new.insert("link".into(), Entry::Link("b".into()));
        new.insert("machine-id".into(), file("2", 0o444));
        new.insert("more".into(), file("", 0o644));
        new.remove("gone");
        new.remove("ssh/ssh_host_rsa_key.pub");
        new.remove("ssh/ssh_host_rsa_key.old");
        assert_eq!(differ(&old(), &new), Differ { changed: set(&["bytes", "link", "mode"]), added: set(&["more"]), removed: set(&["gone", "ssh/ssh_host_rsa_key.old"]) });
        new.insert("same".into(), Entry::File { bytes: b"x".to_vec(), mode: 0o644, owner: (1, 0) });
        assert!(differ(&old(), &new).changed.contains("same"));
    }

    #[test]
    fn what_was_the_old_machines_own_is_handed_on_in_one_line() {
        let state = State { commit: "ab".into(), count: 3, lock: "cd".into(), own: vec!["u-1".into(), "AAAA/+=".into()] };
        let line = state.line();
        assert_eq!(State::of(&line.split(' ').collect::<Vec<_>>()), Ok(state));
        assert!(State::of(&["ab", "x", "cd", "e"]).is_err());
        assert!(State::of(&["ab"]).is_err());
    }

    #[test]
    fn the_uuids_of_fstab_and_of_blkid() {
        assert_eq!(uuids("UUID=aa / ext4 rw 0 1\nUUID=B-1 /boot/efi vfat\ntmpfs /tmp tmpfs\n"), ["aa", "B-1"]);
        assert_eq!(found_uuids("/dev/vda1: LABEL=\"x\" UUID=\"B-1\" TYPE=\"vfat\" PARTUUID=\"no\"\n/dev/x: UUID=\"aa\"\n"), set(&["B-1", "aa"]));
    }

    #[test]
    fn a_package_is_kept_by_its_name_and_version() {
        let files = ["git-2.55.0-r0.0a1b2c3d.apk", "git-daemon-2.55.0-r0.0a1b2c3d.apk", "jq-1.8.1-r0.apk.part"].map(String::from);
        assert_eq!(not_kept("# world: git jq\ngit=2.55.0-r0 Q1x=\njq=1.8.1-r0 Q1y=\ngit-daemon=2.55.0-r1 Q1z=\n", &files), ["jq-1.8.1-r0", "git-daemon-2.55.0-r1"]);
    }

    #[test]
    fn a_lock_loses_the_zones_and_gets_another_version() {
        let lock = "# world: a tzdata b\njq=1.8-r0 x\njqx=1\ntzdata=2026\n";
        assert_eq!(other_version(lock, "jq", "0.1-r0"), "# world: a tzdata b\njq=0.1-r0 x\njqx=1\ntzdata=2026\n");
        assert_eq!(no_zones(lock), "# world: a b\njq=1.8-r0 x\njqx=1\n");
        assert_eq!(no_zones("# world: a tzdata\n"), "# world: a\n");
    }

    #[test]
    fn a_needle_is_found_over_the_edge_of_two_reads() {
        let path = std::env::temp_dir().join(format!("needle-{}", std::process::id()));
        let found = |at: usize| {
            let mut all = vec![b'n'; (1 << 20) + 100];
            all[at..at + 6].copy_from_slice(b"needle");
            std::fs::write(&path, &all).unwrap();
            on_disk(&path.to_string_lossy(), b"needle").unwrap()
        };
        assert!(found(0) && found((1 << 20) - 3) && found((1 << 20) + 94));
        std::fs::write(&path, b"needl").unwrap();
        assert!(!on_disk(&path.to_string_lossy(), b"needle").unwrap());
        std::fs::remove_file(&path).unwrap();
    }
}
