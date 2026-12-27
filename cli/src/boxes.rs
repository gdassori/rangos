//! `ao --deb` and `rang box` (T05.3; D05.3 of plan/design/05-software.md): software that is
//! published as a .deb, in a box: a rootless podman container of the account that asks,
//! set up and entered by distrobox.
//!
//! There is one box of ours, `deb`, made from `IMAGE` by the first `ao --deb`. Nothing here
//! runs as root on the system, and `/etc` does not change: the box belongs to the account.
//! Its places, in the home (D04.14):
//! - `~/.local/share/containers`: images and containers, at podman's own default place;
//! - `~/.local/share/PRODUCT_ID/boxes/deb-home`: the home the programs of the box see, so that
//!   their settings do not mix with those of the system's programs;
//! - `~/.local/share/PRODUCT_ID/boxes/deb-files`: a copy of each .deb file that was installed,
//!   by package name: the file a person gave is usually gone when the box is made again;
//! - `~/.local/share/PRODUCT_ID/export/bin`: one small script per command of those packages, at
//!   the end of the PATH (`/etc/profile.d/boxes.sh`, by the installer);
//! - `~/.config/PRODUCT_ID/deb.list`: what was asked for, one package per line. It is what
//!   `rang box reset` puts back, and the only one of these a backup needs.
//!
//! A box is a convenience and no protection: it sees the whole home, at its own path, and
//! what is installed in it runs as the account. The plan says so before the box is made.
//!
//! `rang box reset deb` makes the box anew. The old one is set aside under another name until
//! the new one has everything the list names, and comes back if anything fails; an interrupted
//! reset is undone by the next request (`recover`). It deletes the container and its image, and no
//! file of the home: the box's own home stays too.
use crate::agent::json_string;
use crate::pkg::{self, Io, Lock, LockError};
use crate::sub;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

/// The one box this module makes and resets.
const BOX: &str = "deb";
/// The name the old box has while a reset makes the new one.
const OLD: &str = "deb.before-reset";
const IMAGE: &str = "docker.io/library/debian:trixie";
/// What must be free to make the box: it takes about 850 MiB (measured in T05.3), and what
/// it is made for comes on top.
const ROOM_MIB: u64 = 1536;
/// A download on a slow line, or a large package, may take this long.
const LONG: Duration = Duration::from_secs(3 * 3600);
const SHORT: Duration = Duration::from_secs(300);
/// The package lists of the box are fetched again when they are older (D05.3: once a day).
const LISTS_AGE: Duration = Duration::from_secs(24 * 3600);
/// How the second line of an exported command starts: only such a file is ever replaced or
/// removed in the export directory.
const MARK: &str = "# Written by ao --deb";
/// The directories of a package whose files are commands.
const BIN_DIRS: &[&str] = &["/usr/bin/", "/bin/", "/usr/games/", "/usr/local/bin/"];

pub const USAGE: &str = "usage: rang box list [--json]\n       rang box reset deb [--yes] [--json]\n";

/// The section of ao(1) on `ao --deb`.
pub fn man_deb() -> String {
    let mut s = String::from(".SH DEB PACKAGES\n");
    s += "\\(lqao \\-\\-deb ./file.deb\\(rq and \\(lqao \\-\\-deb \\fIpackage\\fR\\(rq install software published for Debian, a file or a package of its archive, in a box: a container of the account that asks, named deb, made by podman and distrobox. The first request makes the box: it downloads ";
    s += IMAGE;
    s += " and takes about 850 MiB of the disk. A web address is refused: download the file, look where it came from, and give the file. It takes \\-\\-yes and \\-\\-json like \\fBadd\\fR, shows the plan and asks. Nothing runs as root on the system and /etc does not change.\n";
    s += ".PP\n";
    s += "The commands of the package can be called like any other: a script for each is put in ~/.local/share/\\fIproduct id\\fR/export/bin, which is the last directory of the PATH, so that a command of the system is never replaced. The first call after a start of the machine starts the box. Entries for the launcher are not made, services in a package are not started, and kernel modules cannot be installed.\n";
    s += ".PP\n";
    s += "A box keeps software apart from the system. It is no protection: what is installed there, and the package's own install scripts, run as the account and can read and change every file in its home. The programs of the box have a home of their own for their settings, ~/.local/share/\\fIproduct id\\fR/boxes/deb\\-home.\n";
    s += ".PP\n";
    s += "What was installed is recorded in ~/.config/\\fIproduct id\\fR/deb.list, one package per line, with a copy of each .deb file beside the box; \\(lqrang box reset deb\\(rq puts all of it into a new box (see \\fBrang\\fR(1), BOXES). To take a package away, delete its line there and reset the box. Podman needs a range of ids for the account in /etc/subuid and /etc/subgid: the installer writes one for the account it makes; for another one, root adds a line. On a system without podman and distrobox, \\(lqao podman distrobox\\(rq installs them, and \\(lqao rm podman distrobox\\(rq gives their 74 MiB back.\n";
    s
}

/// The section of rang(1) on `rang box`.
pub fn man_box() -> String {
    let mut s = String::from(".SH BOXES\n");
    s += "\\fBrang box list\\fR prints the boxes of this account, their state and their image, and what \\fBao \\-\\-deb\\fR installed (see \\fBao\\fR(1), DEB PACKAGES).\n";
    s += ".PP\n";
    s += "\\fBrang box reset deb\\fR makes the box of \\fBao \\-\\-deb\\fR anew, with the newest image. It says what goes and asks first: the box with everything that was installed or changed in it by hand, and the programs that run in it. It puts back the packages of ~/.config/\\fIproduct id\\fR/deb.list, and their commands. It touches no file of the home, and the box's own home, with the settings of its programs, stays as well: delete ~/.local/share/\\fIproduct id\\fR/boxes/deb\\-home yourself if you want it empty. It needs the network. The old box is kept until the new one is complete, and is put back when anything fails.\n";
    s
}

/// A package name as dpkg takes it, and nothing `apt-get install` reads as something else: no
/// option, no version (`=`), no release (`/`), and no `-` at the end, which would remove it.
fn valid_name(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 2 && b.len() <= 128 && b[0].is_ascii_alphanumeric() && b[b.len() - 1] != b'-' && b.iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'-' | b'.' | b'_'))
}

/// A command that gets a script in the export directory: a plain file name.
fn valid_command(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty() && b.len() <= 128 && (b[0].is_ascii_alphanumeric() || b[0] == b'_') && b.iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'-' | b'.' | b'_'))
}

fn printable(s: &str) -> String {
    s.chars().take(80).flat_map(char::escape_default).collect()
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Args {
    names: Vec<String>,
    files: Vec<String>,
    yes: bool,
    json: bool,
}

/// What follows `ao --deb`: `--yes`, `--json`, package names, and files (a word with a `/` in
/// it or `.deb` at its end).
fn parse(args: &[String]) -> Result<Args, String> {
    let mut a = Args::default();
    let mut flags = true;
    for w in args {
        if flags && w.starts_with('-') {
            match w.as_str() {
                "--" => flags = false,
                "--yes" | "-y" => a.yes = true,
                "--json" => a.json = true,
                _ => return Err(format!("unknown flag: {}", printable(w))),
            }
        } else if w.contains("://") {
            return Err(format!("{} is a web address: download the file first, and give the file", printable(w)));
        } else if w.contains('/') || w.ends_with(".deb") {
            a.files.push(w.clone());
        } else if valid_name(w) {
            a.names.push(w.clone());
        } else {
            return Err(format!("neither a package name nor a .deb file: {}", printable(w)));
        }
    }
    if a.names.is_empty() && a.files.is_empty() {
        return Err("missing package name or .deb file".to_string());
    }
    Ok(a)
}

/// Whether `path` is a .deb file: an `ar` archive that starts with the member every one has.
fn check_file(path: &str) -> Result<(), String> {
    let p = Path::new(path);
    let mut head = Vec::new();
    match std::fs::metadata(p) {
        Ok(m) if !m.is_file() => return Err(format!("{} is not a file", printable(path))),
        Ok(_) => {}
        Err(e) => return Err(format!("{}: {e}", printable(path))),
    }
    std::fs::File::open(p).and_then(|f| f.take(21).read_to_end(&mut head)).map_err(|e| format!("{}: {e}", printable(path)))?;
    if head != b"!<arch>\ndebian-binary" {
        return Err(format!("{} is not a .deb file", printable(path)));
    }
    Ok(())
}

/// The record: package name, and whether it came from a file.
type List = BTreeMap<String, bool>;

/// A line is `<name>`, or `<name> file`; `#` starts a comment.
fn parse_list(text: &str) -> List {
    text.lines()
        .filter_map(|l| {
            let mut w = l.split('#').next().unwrap_or("").split_whitespace();
            let name = w.next().filter(|n| valid_name(n))?;
            Some((name.to_string(), w.next() == Some("file")))
        })
        .collect()
}

fn list_text(list: &List) -> String {
    let mut s = String::from("# The .deb packages of the box deb: what `ao --deb` installed and `rang box reset deb` puts back.\n");
    for (name, file) in list {
        s += &format!("{name}{}\n", if *file { " file" } else { "" });
    }
    s
}

/// The commands among the files of a package (`dpkg-query -L`): name and path in the box.
fn commands_in(files: &str) -> BTreeMap<String, String> {
    files
        .lines()
        .filter_map(|f| {
            let name = BIN_DIRS.iter().find_map(|d| f.strip_prefix(d))?;
            valid_command(name).then(|| (name.to_string(), f.to_string()))
        })
        .collect()
}

/// The script of an exported command. distrobox would offer to make a box that is missing,
/// from an image of its own choice: that is looked at first.
fn script(name: &str, path: &str) -> String {
    format!(
        "#!/bin/sh\n{MARK}: {path} of the box {BOX}. rang box reset {BOX} writes it again.\n\
         podman container exists {BOX} || {{ echo \"{name}: the box {BOX} is not there: rang box reset {BOX} makes it again\" >&2; exit 127; }}\n\
         exec distrobox enter --name {BOX} -- {path} \"$@\"\n"
    )
}

/// The free MiB in the output of `df -Pk <directory>`: the field before the percentage.
fn free_mib(df: &str) -> Option<u64> {
    let f: Vec<&str> = df.lines().last()?.split_whitespace().collect();
    let at = f.iter().position(|w| w.ends_with('%'))?;
    Some(f.get(at.checked_sub(1)?)?.parse::<u64>().ok()? / 1024)
}

/// Writes `bytes` to `path` in one step, with the mode `mode`.
fn write(path: &Path, bytes: &[u8], mode: u32) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("cannot write {}: {e}", path.display());
    let dir = path.parent().unwrap_or(Path::new("/"));
    std::fs::create_dir_all(dir).map_err(failed)?;
    let new = dir.join(format!(".new-{}", std::process::id()));
    let done = std::fs::write(&new, bytes)
        .and_then(|_| std::fs::set_permissions(&new, std::fs::Permissions::from_mode(mode)))
        .and_then(|_| std::fs::rename(&new, path));
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    done.map_err(failed)
}

/// What the module works with: the places of the account, and the two programs.
struct Boxes {
    home: PathBuf,
    /// `~/.local/share/PRODUCT_ID`
    data: PathBuf,
    /// `~/.config/PRODUCT_ID/deb.list`
    list: PathBuf,
    podman: PathBuf,
    distrobox: PathBuf,
}

impl Boxes {
    /// The account's own. `Err` is the one line that says why there can be none.
    fn of_account() -> Result<Boxes, String> {
        if pkg::is_root() {
            return Err("a box belongs to an account and lives in its home: run this as that account, not as root".to_string());
        }
        let home = std::env::var_os("HOME").map(PathBuf::from).filter(|h| h.is_absolute() && h.is_dir()).ok_or("no home directory (HOME)")?;
        let path = std::env::var_os("PATH").unwrap_or_default();
        let find = |name: &str| std::env::split_paths(&path).find_map(|d| crate::cnf::command_in(&d, name));
        let (Some(podman), Some(distrobox)) = (find("podman"), find("distrobox")) else {
            return Err("boxes need podman and distrobox, which are not both installed: ao podman distrobox".to_string());
        };
        Ok(Boxes::at(home, &pkg::product_id(), podman, distrobox))
    }

    fn at(home: PathBuf, id: &str, podman: PathBuf, distrobox: PathBuf) -> Boxes {
        Boxes { data: home.join(".local/share").join(id), list: home.join(".config").join(id).join("deb.list"), home, podman, distrobox }
    }

    fn box_home(&self) -> PathBuf {
        self.data.join("boxes/deb-home")
    }
    fn file_of(&self, name: &str) -> PathBuf {
        self.data.join("boxes/deb-files").join(format!("{name}.deb"))
    }
    fn exports(&self) -> PathBuf {
        self.data.join("export/bin")
    }
    /// Its time is that of the last `apt-get update` in the box.
    fn lists_stamp(&self) -> PathBuf {
        self.data.join("boxes/deb-lists")
    }

    /// One request at a time.
    fn lock(&self, who: &str, io: &mut Io) -> Result<Lock, String> {
        Lock::take(&self.data.join("boxes/lock"), Duration::from_secs(120), &mut || io.fail(&format!("{who}: another request works on the box: waiting for it"))).map_err(|e| match e {
            LockError::Busy => "another request still works on the box; nothing was changed".to_string(),
            LockError::Failed(e) => format!("cannot take the lock: {e}; nothing was changed"),
        })
    }

    fn read_list(&self) -> Result<List, String> {
        match std::fs::read_to_string(&self.list) {
            Ok(t) => Ok(parse_list(&t)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(List::new()),
            Err(e) => Err(format!("cannot read {}: {e}", self.list.display())),
        }
    }

    /// Runs one of the two programs, in the home. What it prints is progress: it goes to
    /// stderr, stdout has the answer of this program only.
    fn run(&self, program: &Path, args: &[&str], limit: Duration) -> bool {
        let mut c = Command::new(program);
        c.args(args).current_dir(&self.home).env("PWD", &self.home);
        match std::io::stderr().as_fd().try_clone_to_owned() {
            Ok(fd) => c.stdout(fd),
            Err(_) => c.stdout(Stdio::null()),
        };
        sub::status(&mut c, limit) == Some(true)
    }
    fn podman(&self, args: &[&str]) -> bool {
        self.run(&self.podman, args, LONG)
    }
    /// What a podman command prints, if it succeeds.
    fn ask(&self, args: &[&str]) -> Option<String> {
        let mut c = Command::new(&self.podman);
        c.args(args).current_dir(&self.home).stdin(Stdio::null()).stderr(Stdio::null());
        sub::capture(&mut c, 4 << 20, SHORT).filter(|(ok, _)| *ok).map(|(_, out)| String::from_utf8_lossy(&out).into_owned())
    }

    /// The names of the containers of the account.
    fn names(&self) -> Result<Vec<String>, String> {
        let mut c = Command::new(&self.podman);
        c.args(["ps", "-a", "--format", "{{.Names}}"]).current_dir(&self.home).stdin(Stdio::null());
        match sub::capture(&mut c, 1 << 20, SHORT) {
            Some((true, out)) => Ok(String::from_utf8_lossy(&out).lines().map(|l| l.trim().to_string()).collect()),
            _ => Err("podman does not work for this account (what it says is above)".to_string()),
        }
    }

    /// Undoes a reset that was interrupted: while the old box is still set aside, it is the one
    /// that is complete. Returns whether there is a box then.
    fn recover(&self) -> Result<bool, String> {
        let names = self.names()?;
        let there = |n: &str| names.iter().any(|x| x == n);
        if !there(OLD) {
            return Ok(there(BOX));
        }
        if (!there(BOX) || self.remove(BOX)) && self.podman(&["rename", OLD, BOX]) {
            return Ok(true);
        }
        Err(format!("the box set aside by an interrupted reset cannot be put back: podman rename {OLD} {BOX}"))
    }

    /// Removes a container, with the unnamed volumes that are only its own. A directory of the
    /// home that it saw is no part of it.
    fn remove(&self, name: &str) -> bool {
        self.podman(&["rm", "--force", "--volumes", "--time", "2", name])
    }

    fn room(&self) -> Result<(), String> {
        let mut c = Command::new("df");
        c.arg("-Pk").arg(&self.home).stdin(Stdio::null());
        match sub::capture(&mut c, 1 << 16, SHORT).and_then(|(_, out)| free_mib(&String::from_utf8_lossy(&out))) {
            Some(free) if free < ROOM_MIB => Err(format!("a new box needs {ROOM_MIB} MiB of free disk, and {free} MiB are free; nothing was changed")),
            _ => Ok(()),
        }
    }

    /// Gets the image, the first thing that needs the network and before anything changes.
    fn pull(&self) -> Result<(), String> {
        if self.podman(&["pull", IMAGE]) {
            return Ok(());
        }
        Err(format!("{IMAGE} cannot be downloaded (podman says why above): a new box needs the network; nothing was changed"))
    }

    /// Makes the box and has distrobox set it up, which installs what it needs in there.
    fn make(&self) -> Result<(), String> {
        let home = self.box_home();
        std::fs::create_dir_all(&home).map_err(|e| format!("cannot make {}: {e}", home.display()))?;
        let home = home.to_string_lossy();
        let _ = std::fs::remove_file(self.lists_stamp());
        if !self.run(&self.distrobox, &["create", "--yes", "--no-entry", "--name", BOX, "--image", IMAGE, "--home", &home], LONG) {
            return Err("distrobox cannot make the box (what it says is above)".to_string());
        }
        self.start()
    }

    /// Starts the box if it is not running, and waits until it is set up.
    fn start(&self) -> Result<(), String> {
        if self.run(&self.distrobox, &["enter", "--no-workdir", "--name", BOX, "--", "true"], LONG) {
            return Ok(());
        }
        Err("the box does not start: distrobox cannot set it up (without a network a new box never is)".to_string())
    }

    fn apt(&self, args: &[&str]) -> bool {
        let mut a = vec!["exec", "--user", "root", "--env", "DEBIAN_FRONTEND=noninteractive", BOX, "apt-get", "-y", "-o", "Dpkg::Options::=--force-confold"];
        a.extend(args);
        self.podman(&a)
    }

    /// Installs `words` (names, and paths of files) in the running box.
    fn install(&self, words: &[String], io: &mut Io) -> Result<(), String> {
        if words.is_empty() {
            return Ok(());
        }
        let stamp = self.lists_stamp();
        let fresh = std::fs::metadata(&stamp).and_then(|m| m.modified()).ok().and_then(|t| SystemTime::now().duration_since(t).ok()).is_some_and(|age| age < LISTS_AGE);
        if !fresh {
            if self.apt(&["update"]) {
                write(&stamp, b"", 0o644)?;
            } else {
                // A file whose dependencies are there needs no list.
                io.fail("ao: the package lists of the box cannot be fetched: going on with the ones it has");
            }
        }
        let mut a = vec!["install", "--"];
        a.extend(words.iter().map(String::as_str));
        if self.apt(&a) {
            return Ok(());
        }
        Err(format!("apt-get cannot install {} in the box (what it says is above)", words.iter().map(|w| w.rsplit('/').next().unwrap_or(w)).collect::<Vec<_>>().join(" ")))
    }

    /// Makes the export directory hold the commands of the packages in `list`, and no other
    /// script of ours. Returns the commands of `of`.
    fn export(&self, list: &List, of: &[String]) -> Result<Vec<String>, String> {
        let dir = self.exports();
        let mut all = BTreeMap::new();
        let mut asked = Vec::new();
        for name in list.keys() {
            let commands = self.ask(&["exec", BOX, "dpkg-query", "-L", name]).map(|f| commands_in(&f)).unwrap_or_default();
            if of.contains(name) {
                asked.extend(commands.keys().cloned());
            }
            all.extend(commands);
        }
        let ours = |p: &Path| p.symlink_metadata().is_ok_and(|m| m.is_file()) && std::fs::read_to_string(p).is_ok_and(|t| t.lines().nth(1).is_some_and(|l| l.starts_with(MARK)));
        for (name, path) in &all {
            let to = dir.join(name);
            if to.symlink_metadata().is_ok() && !ours(&to) {
                return Err(format!("{} is there and was not written by ao: move it away", to.display()));
            }
            write(&to, script(name, path).as_bytes(), 0o755)?;
        }
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            if !e.file_name().to_str().is_some_and(|n| all.contains_key(n)) && ours(&e.path()) {
                let _ = std::fs::remove_file(e.path());
            }
        }
        Ok(asked)
    }

    /// What `apt-get install` gets to put a list back, and the names of the packages whose file
    /// is not here.
    fn words(&self, list: &List) -> (Vec<String>, Vec<String>) {
        let (mut words, mut missing) = (Vec::new(), Vec::new());
        for (name, file) in list {
            let copy = self.file_of(name);
            match file {
                false => words.push(name.clone()),
                true if copy.is_file() => words.push(copy.to_string_lossy().into_owned()),
                true => missing.push(name.clone()),
            }
        }
        (words, missing)
    }

    /// `ao --deb`, once it is parsed and the files are looked at.
    fn deb(&self, a: &Args, io: &mut Io) -> Result<(), Failed> {
        let _lock = self.lock("ao --deb", io)?;
        let there = self.recover()?;
        let mut list = self.read_list()?;
        let asked: Vec<&str> = a.names.iter().chain(&a.files).map(String::as_str).collect();
        io.say(&format!("ao: route deb: {}", asked.join(" ")));
        let mut back = Vec::new();
        if there {
            io.say(&format!("ao: plan: install in the box {BOX}"));
        } else {
            self.room()?;
            io.say(&format!("ao: plan: make the box {BOX} first, from {IMAGE}: about 850 MiB of the disk, and some minutes; then install in it"));
            io.say("ao: a box keeps software apart from the system. It is no protection: what is installed there runs as this account, and can read and change every file in your home");
            let missing;
            (back, missing) = self.words(&list);
            if !back.is_empty() {
                io.say(&format!("ao: plan: the packages of {} are put back too", self.list.display()));
            }
            self.say_missing(&missing, io);
        }
        io.confirm(a.yes).map_err(Failed::Said)?;
        if there {
            self.start()?;
        } else {
            self.pull()?;
            if let Err(e) = self.make().and_then(|_| self.install(&back, io)) {
                // A box that is not complete would be taken for one the next time.
                self.remove(BOX);
                return Err(format!("{e}; the new box was removed again").into());
            }
        }
        // The files, copied to where the box and the next reset find them; under their
        // package's name once they are installed.
        let mut words = a.names.clone();
        let mut new = Vec::new();
        let done = (|| {
            for (i, f) in a.files.iter().enumerate() {
                let copy = self.data.join("boxes/deb-files").join(format!(".new-{i}.deb"));
                std::fs::create_dir_all(copy.parent().unwrap_or(&self.data)).and_then(|_| std::fs::copy(f, &copy)).map_err(|e| format!("cannot copy {}: {e}", printable(f)))?;
                new.push((copy.clone(), String::new()));
                let copy = copy.to_string_lossy().into_owned();
                let name = self.ask(&["exec", BOX, "dpkg-deb", "--field", &copy, "Package"]).map(|n| n.trim().to_string()).filter(|n| valid_name(n));
                new[i].1 = name.ok_or(format!("{} names no package: it is damaged", printable(f)))?;
                words.push(copy);
            }
            self.install(&words, io)
        })();
        if let Err(e) = done {
            for (copy, _) in &new {
                let _ = std::fs::remove_file(copy);
            }
            return Err(e.into());
        }
        let mut names = a.names.clone();
        for (copy, name) in new {
            std::fs::rename(&copy, self.file_of(&name)).map_err(|e| format!("cannot keep the file of {name}: {e}"))?;
            names.push(name);
        }
        for (i, name) in names.iter().enumerate() {
            list.insert(name.clone(), i >= a.names.len());
        }
        write(&self.list, list_text(&list).as_bytes(), 0o644)?;
        let commands = self.export(&list, &names)?;
        io.say(&format!("ao: installed in the box {BOX}: {}", names.join(" ")));
        if commands.is_empty() {
            io.say(&format!("ao: no command came with it; a shell in the box: distrobox enter {BOX}"));
        } else {
            io.say(&format!("ao: its commands: {}", commands.join(" ")));
            self.say_path(&commands, io);
        }
        if a.json {
            let _ = writeln!(io.out, "{{\"ok\":true,\"verb\":\"deb\",\"route\":\"deb\",\"box\":\"{BOX}\",\"made\":{},\"packages\":{},\"commands\":{}}}", !there, pkg::json_names(&names), pkg::json_names(&commands));
        }
        Ok(())
    }

    /// Commands that typing their name does not reach: another one comes first on the PATH,
    /// or this session does not have the directory.
    fn say_path(&self, commands: &[String], io: &mut Io) {
        let dir = self.exports();
        let path = std::env::var_os("PATH").unwrap_or_default();
        if !std::env::split_paths(&path).any(|d| d == dir) {
            io.say(&format!("ao: {} is not on the PATH of this session: log in again", dir.display()));
            return;
        }
        let first: Vec<&str> = commands.iter().map(String::as_str).filter(|c| std::env::split_paths(&path).take_while(|d| *d != dir).any(|d| crate::cnf::command_in(&d, c).is_some())).collect();
        if !first.is_empty() {
            io.say(&format!("ao: the system has commands of the same name, and they come first: {}; those of the box are in {}", first.join(" "), dir.display()));
        }
    }

    fn say_missing(&self, missing: &[String], io: &mut Io) {
        if !missing.is_empty() {
            io.say(&format!("not put back, because their .deb files are not here any more: {} (install them again with ao --deb ./<file>)", missing.join(" ")));
        }
    }

    /// `rang box reset deb`.
    fn reset(&self, yes: bool, io: &mut Io) -> Result<(), Failed> {
        let _lock = self.lock("rang box reset", io)?;
        let there = self.recover()?;
        let list = self.read_list()?;
        if !there && list.is_empty() {
            return Err(format!("there is no box {BOX}; ao --deb makes it").into());
        }
        let (words, missing) = self.words(&list);
        if there {
            io.say(&format!("goes: the box {BOX}, with everything that was installed or changed in it by hand; programs that run in it are ended"));
        }
        let names: Vec<&str> = list.keys().map(String::as_str).filter(|n| !missing.iter().any(|m| m == n)).collect();
        io.say(&format!("comes: a new box from {IMAGE}, with the packages of {}: {}", self.list.display(), if names.is_empty() { "none".to_string() } else { names.join(" ") }));
        self.say_missing(&missing, io);
        io.say(&format!("stays: every file of your home, and the settings of the box's programs in {}", self.box_home().display()));
        self.room()?;
        io.confirm_as("rang box", yes).map_err(Failed::Said)?;
        let image = self.ask(&["container", "inspect", "--format", "{{.Image}}", BOX]).map(|i| i.trim().to_string());
        self.pull()?;
        if there && !(self.podman(&["stop", "--time", "2", BOX]) && self.podman(&["rename", BOX, OLD])) {
            return Err(format!("the box cannot be set aside; the next request puts it back ({OLD})").into());
        }
        if let Err(e) = self.make().and_then(|_| self.install(&words, io)) {
            self.remove(BOX);
            let after = match there {
                true if self.podman(&["rename", OLD, BOX]) => "the old box is back, as it was".to_string(),
                true => format!("the old box is there, as {OLD}, and the next request puts it back"),
                false => "the new box was removed again".to_string(),
            };
            return Err(format!("{e}; {after}").into());
        }
        if there && !self.remove(OLD) {
            return Err(format!("the new box is ready, and the old one cannot be removed: podman rm --force {OLD}").into());
        }
        // The old image, unless it is still the one in use: podman keeps that one.
        if let Some(image) = image {
            self.ask(&["rmi", &image]);
        }
        let commands = self.export(&list, &list.keys().cloned().collect::<Vec<_>>())?;
        io.say(&format!("rang box: the box {BOX} is new; its commands: {}", if commands.is_empty() { "none".to_string() } else { commands.join(" ") }));
        if io.json {
            let _ = writeln!(io.out, "{{\"ok\":true,\"verb\":\"reset\",\"box\":\"{BOX}\",\"packages\":[{}],\"missing\":{},\"commands\":{}}}", names.iter().map(|n| json_string(n)).collect::<Vec<_>>().join(","), pkg::json_names(&missing), pkg::json_names(&commands));
        }
        Ok(())
    }

    /// `rang box list`: the boxes distrobox made for this account, and ours with its packages.
    fn show(&self, io: &mut Io) -> Result<(), Failed> {
        self.names()?;
        let rows = self.ask(&["ps", "-a", "--filter", "label=manager=distrobox", "--format", "{{.Names}}\t{{.Status}}\t{{.Image}}"]).unwrap_or_default();
        let packages: Vec<String> = self.read_list()?.into_keys().collect();
        let mut objects = Vec::new();
        for row in rows.lines() {
            let mut f = row.split('\t').map(str::trim);
            let (name, status, image) = (f.next().unwrap_or(""), f.next().unwrap_or(""), f.next().unwrap_or(""));
            let own: &[String] = if name == BOX { &packages } else { &[] };
            if io.json {
                objects.push(format!("{{\"name\":{},\"status\":{},\"image\":{},\"packages\":{}}}", json_string(name), json_string(status), json_string(image), pkg::json_names(own)));
            } else {
                io.say(&format!("{name}  {status}  {image}{}{}", if own.is_empty() { "" } else { "  ao --deb: " }, own.join(" ")));
            }
        }
        if io.json {
            let _ = writeln!(io.out, "[{}]", objects.join(","));
        } else if rows.trim().is_empty() {
            io.say("no box; ao --deb makes one");
        }
        Ok(())
    }
}

/// Why a request ended.
#[derive(Debug, PartialEq, Eq)]
enum Failed {
    /// Said already, with this exit status (a question that was not answered with yes).
    Said(u8),
    Why(String),
}

impl From<String> for Failed {
    fn from(why: String) -> Failed {
        Failed::Why(why)
    }
}

fn end(who: &str, done: Result<(), Failed>, io: &mut Io) -> u8 {
    match done {
        Ok(()) => 0,
        Err(Failed::Said(status)) => status,
        Err(Failed::Why(why)) => {
            io.fail(&format!("{who}: {why}"));
            1
        }
    }
}

/// `ao --deb [--yes] [--json] <package|./file.deb>...` as typed by the user. Exit codes: D03.14.
pub fn run_deb(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let a = match parse(args) {
        Ok(a) => a,
        Err(e) => {
            let _ = writeln!(err, "ao --deb: {e}");
            return 2;
        }
    };
    let mut io = Io { out, err, json: a.json };
    let done = a.files.iter().try_for_each(|f| check_file(f)).and_then(|_| Boxes::of_account()).map_err(|e| Failed::Why(format!("{e}; nothing was changed")));
    end("ao --deb", done.and_then(|b| b.deb(&a, &mut io)), &mut io)
}

/// `rang box list [--json]` and `rang box reset deb [--yes] [--json]`.
pub fn run_box(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let (mut words, mut yes, mut json) = (Vec::new(), false, false);
    for a in args {
        match a.as_str() {
            "--help" => {
                let _ = write!(out, "{USAGE}");
                return 0;
            }
            "--yes" | "-y" => yes = true,
            "--json" => json = true,
            _ if a.starts_with('-') => {
                let _ = writeln!(err, "rang box: unknown flag: {}", printable(a));
                return 2;
            }
            _ => words.push(a.as_str()),
        }
    }
    let reset = match words[..] {
        ["list"] if !yes => false,
        ["reset", BOX] => true,
        ["reset", other] => {
            let _ = writeln!(err, "rang box: only the box {BOX}, which ao --deb made, can be made again, not {}: nobody recorded what is in another one; nothing was changed", printable(other));
            return 2;
        }
        _ => {
            let _ = write!(err, "{USAGE}");
            return 2;
        }
    };
    let mut io = Io { out, err, json };
    let done = Boxes::of_account().map_err(Failed::Why);
    end("rang box", done.and_then(|b| if reset { b.reset(yes, &mut io) } else { b.show(&mut io) }), &mut io)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_words_after_deb_are_names_files_and_flags() {
        let a = parse(&args(&["--yes", "hello", "./a.deb", "b.deb", "/tmp/c", "--json"])).unwrap();
        assert_eq!(a, Args { names: args(&["hello"]), files: args(&["./a.deb", "b.deb", "/tmp/c"]), yes: true, json: true });
        for good in ["g++", "libstdc++6", "0ad", "code-insiders", "python3.13"] {
            assert_eq!(parse(&args(&[good])).unwrap().names, [good]);
        }
        // What apt-get would read as something else than the name of a package to install.
        for bad in ["foo-", "foo=1.0", "foo:amd64", "-f", "*", "x;id", "a b", "", "é", "x"] {
            assert!(parse(&args(&["--", bad])).is_err(), "{bad:?}");
        }
        assert_eq!(parse(&args(&["--purge"])).unwrap_err(), "unknown flag: --purge");
        assert_eq!(parse(&args(&["--yes"])).unwrap_err(), "missing package name or .deb file");
        assert!(parse(&args(&["https://example.invalid/x.deb"])).unwrap_err().contains("download the file first"));
    }

    #[test]
    fn the_list_is_read_as_it_is_written() {
        let l = List::from([("code".to_string(), true), ("hello".to_string(), false)]);
        assert_eq!(parse_list(&list_text(&l)), l);
        assert_eq!(parse_list("# x\n\n  hello  # by hand\ncode file\n-o\n../../x file\n"), l);
    }

    #[test]
    fn the_commands_of_a_package_are_plain_names_in_the_directories_of_commands() {
        let files = "/.\n/usr\n/usr/bin\n/usr/bin/hello\n/usr/games/ttt\n/usr/sbin/daemon\n/usr/share/doc/hello/copyright\n/usr/bin/sub/dir\n/usr/bin/a b\n/usr/bin/$(id)\n/usr/bin/..\n/bin/x+y\n";
        assert_eq!(commands_in(files).into_iter().collect::<Vec<_>>(), [("hello", "/usr/bin/hello"), ("ttt", "/usr/games/ttt"), ("x+y", "/bin/x+y")].map(|(a, b)| (a.to_string(), b.to_string())));
    }

    #[test]
    fn free_space_is_the_field_before_the_percentage() {
        assert_eq!(free_mib("Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/mapper/x 4000000 1000000 2097152  34% /\n"), Some(2048));
        assert_eq!(free_mib("df: no"), None);
    }

    /// A home with a podman and a distrobox that only keep a list of containers and write down
    /// what they are asked. A program fails when the file `fail` holds the start of its words.
    struct Fake {
        dir: PathBuf,
        b: Boxes,
    }
    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
    impl Fake {
        fn new(test: &str) -> Fake {
            let dir = std::env::temp_dir().join(format!("boxes-{test}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("home")).unwrap();
            std::fs::write(dir.join("names"), "").unwrap();
            let head = format!(
                "#!/bin/sh\ncd '{}'\nn=${{0##*/}}\necho \"$n $*\" >> log\n\
                 if [ -s fail ]; then f=$(cat fail); case \"$n $*\" in \"$f\"*) exit 1 ;; esac; fi\n\
                 gone() {{ grep -vx \"$1\" names > new; mv new names; }}\n",
                dir.display()
            );
            let podman = "case $1 in ps) cat names ;; rm) for l; do :; done; gone \"$l\" ;; rename) gone \"$2\"; echo \"$3\" >> names ;;\n\
                          container) echo old-image ;;\n\
                          exec) case \"$*\" in *dpkg-deb*) sed -n 's/^Package: //p' \"$5\" ;; *'-L hello') echo /usr/bin/hello ;; *'-L tool') echo /usr/bin/tool ;; esac ;; esac\n";
            let distrobox = "[ $1 != create ] || echo deb >> names\n";
            for (name, body) in [("podman", podman), ("distrobox", distrobox)] {
                // `cp` writes the file that is run: a file this process had open for writing may be
                // busy, by the child of another test (as with the lock, in `call`).
                std::fs::write(dir.join("text"), format!("{head}{body}")).unwrap();
                let made = Command::new("sh").current_dir(&dir).args(["-c", "cp text \"$1\" && chmod 755 \"$1\"", "sh", name]).status();
                assert!(made.unwrap().success());
            }
            let b = Boxes::at(dir.join("home"), "pid", dir.join("podman"), dir.join("distrobox"));
            Fake { dir, b }
        }
        fn fail(&self, words: &str) {
            std::fs::write(self.dir.join("fail"), words).unwrap();
        }
        fn names(&self) -> String {
            std::fs::read_to_string(self.dir.join("names")).unwrap()
        }
        fn log(&self) -> String {
            let l = std::fs::read_to_string(self.dir.join("log")).unwrap_or_default();
            let _ = std::fs::remove_file(self.dir.join("log"));
            l
        }
        /// `ao --deb` or, without words, `rang box reset deb`: exit status, stdout, stderr.
        fn call(&self, deb: &[&str], yes: bool) -> (u8, String, String) {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let mut io = Io { out: &mut out, err: &mut err, json: false };
            let code = if deb.is_empty() {
                let done = self.b.reset(yes, &mut io);
                end("rang box", done, &mut io)
            } else {
                let mut a = parse(&args(deb)).unwrap();
                a.yes = yes;
                let done = self.b.deb(&a, &mut io);
                end("ao --deb", done, &mut io)
            };
            // The lock is held for a moment longer where another test starts a program just then: its
            // child has the open file until it runs that program.
            let err = String::from_utf8(err).unwrap().lines().filter(|l| !l.ends_with(": waiting for it")).map(|l| format!("{l}\n")).collect();
            (code, String::from_utf8(out).unwrap(), err)
        }
        fn exports(&self) -> Vec<String> {
            let mut v: Vec<String> = std::fs::read_dir(self.b.exports()).into_iter().flatten().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
            v.sort();
            v
        }
    }

    #[test]
    fn the_first_request_makes_the_box_and_the_next_one_uses_it() {
        let f = Fake::new("first");
        // Nobody to ask: the plan, and nothing made.
        let (code, out, err) = f.call(&["hello"], false);
        assert_eq!((code, f.names().as_str()), (2, ""));
        assert!(out.contains("make the box deb first") && out.contains("It is no protection"), "{out}");
        assert!(err.contains("nothing was changed"), "{err}");
        assert!(!f.log().contains("pull") && !f.b.list.exists());

        let (code, out, err) = f.call(&["hello"], true);
        assert_eq!((code, err.as_str(), f.names().as_str()), (0, "", "deb\n"));
        assert!(out.ends_with("log in again\n") && out.contains("its commands: hello\n"), "{out}");
        assert!(f.log().contains(&format!("distrobox create --yes --no-entry --name deb --image {IMAGE} --home {}", f.b.box_home().display())));

        // A file: its copy is what is installed, and stays under the name of its package.
        let deb = f.dir.join("home/x.deb");
        std::fs::write(&deb, "Package: tool\n").unwrap();
        let (code, out, _) = f.call(&[deb.to_str().unwrap()], true);
        assert_eq!(code, 0);
        assert!(!out.contains("make the box"));
        std::fs::remove_file(&deb).unwrap();
        assert!(f.b.file_of("tool").is_file());
        assert_eq!(f.b.read_list().unwrap(), List::from([("hello".to_string(), false), ("tool".to_string(), true)]));
        assert_eq!(f.exports(), ["hello", "tool"]);
        let log = f.log();
        assert!(!log.contains("create") && !log.contains("apt-get -y -o Dpkg::Options::=--force-confold update"), "{log}");
    }

    #[test]
    fn a_box_that_cannot_be_made_leaves_nothing_behind() {
        let f = Fake::new("offline");
        f.fail("podman pull");
        let (code, _, err) = f.call(&["hello"], true);
        assert!(code == 1 && err.contains("needs the network; nothing was changed"), "{err}");
        for step in ["distrobox create", "distrobox enter"] {
            f.fail(step);
            let (code, _, err) = f.call(&["hello"], true);
            assert!(code == 1 && err.contains("the new box was removed again"), "{err}");
        }
        assert_eq!(f.names(), "");
        assert!(!f.b.list.exists() && f.exports().is_empty());
    }

    #[test]
    fn a_file_that_names_no_package_or_is_refused_by_apt_is_not_kept() {
        let f = Fake::new("damaged");
        let deb = f.dir.join("home/x.deb");
        for (text, fail) in [("Package: ../../x\n", ""), ("nothing\n", ""), ("Package: tool\n", "podman exec --user root --env DEBIAN_FRONTEND=noninteractive deb apt-get -y -o Dpkg::Options::=--force-confold install")] {
            std::fs::write(&deb, text).unwrap();
            f.fail(fail);
            assert_eq!(f.call(&[deb.to_str().unwrap()], true).0, 1, "{text}");
        }
        assert_eq!(std::fs::read_dir(f.b.data.join("boxes/deb-files")).unwrap().count(), 0);
        assert!(!f.b.list.exists());
    }

    #[test]
    fn a_reset_puts_the_list_back_and_touches_no_file_of_the_person() {
        let f = Fake::new("reset");
        assert_eq!(f.call(&["hello"], true).0, 0);
        let own = [f.b.home.join("mine"), f.b.box_home().join("mine"), f.b.exports().join("mine"), f.b.exports().join("link")];
        for p in &own[..3] {
            std::fs::write(p, "#!/bin/sh\nmine\n").unwrap();
        }
        std::os::unix::fs::symlink(f.b.exports().join("hello"), &own[3]).unwrap();
        // An exported command of a package that is no longer listed goes.
        write(&f.b.exports().join("stale"), script("stale", "/usr/bin/stale").as_bytes(), 0o755).unwrap();
        // A file the backup did not bring back.
        std::fs::write(&f.b.list, "hello\ngone file\n").unwrap();
        f.log();

        let (code, out, err) = f.call(&[], false);
        assert_eq!(code, 2);
        assert!(out.contains("goes: the box deb") && out.contains("not here any more: gone") && out.contains("stays: every file of your home"), "{out}");
        assert!(err.starts_with("rang box: not confirmed"), "{err}");
        assert_eq!(f.log(), "podman ps -a --format {{.Names}}\n");

        let (code, out, err) = f.call(&[], true);
        assert_eq!((code, err.as_str(), f.names().as_str()), (0, "", "deb\n"));
        assert!(out.ends_with("the box deb is new; its commands: hello\n"), "{out}");
        assert!(own.iter().all(|p| p.symlink_metadata().is_ok()));
        assert_eq!(f.exports(), ["hello", "link", "mine"]);
        // The old box went last, after the packages were put back.
        let log = f.log();
        let at = |w: &str| log.find(w).unwrap_or_else(|| panic!("no {w} in {log}"));
        assert!(at("pull") < at("rename deb ") && at("rename deb ") < at("create") && at("install -- hello") < at("rm --force"), "{log}");
    }

    #[test]
    fn a_reset_that_fails_or_was_interrupted_gives_the_old_box_back() {
        let f = Fake::new("undo");
        assert_eq!(f.call(&["hello"], true).0, 0);
        f.log();
        f.fail("podman pull");
        let (code, _, err) = f.call(&[], true);
        assert!(code == 1 && err.contains("nothing was changed") && !f.log().contains("rename"), "{err}");
        for step in ["distrobox create", "distrobox enter"] {
            f.fail(step);
            let (code, _, err) = f.call(&[], true);
            assert!(code == 1 && err.contains("the old box is back, as it was"), "{err}");
            assert_eq!(f.names(), "deb\n", "{step}");
        }
        assert_eq!(f.exports(), ["hello"]);
        // Cut off while the new box was being made, and before it was.
        f.fail("");
        for names in ["deb.before-reset\ndeb\n", "deb.before-reset\n"] {
            std::fs::write(f.dir.join("names"), names).unwrap();
            assert_eq!(f.b.recover(), Ok(true));
            assert_eq!(f.names(), "deb\n");
        }
    }

    #[test]
    fn a_foreign_file_with_the_name_of_a_command_is_left_alone() {
        let f = Fake::new("foreign");
        std::fs::create_dir_all(f.b.exports()).unwrap();
        std::fs::write(f.b.exports().join("hello"), "mine").unwrap();
        let (code, _, err) = f.call(&["hello"], true);
        assert!(code == 1 && err.contains("was not written by ao"), "{err}");
        assert_eq!(std::fs::read_to_string(f.b.exports().join("hello")).unwrap(), "mine");
    }

    #[test]
    fn only_a_deb_file_is_one() {
        let f = Fake::new("file");
        let p = f.dir.join("a.deb");
        let path = p.to_str().unwrap();
        assert!(check_file(path).is_err());
        std::fs::write(&p, "<html>").unwrap();
        assert!(check_file(path).unwrap_err().ends_with("is not a .deb file"));
        std::fs::write(&p, "!<arch>\ndebian-binary   1").unwrap();
        assert_eq!(check_file(path), Ok(()));
        assert!(check_file(f.dir.to_str().unwrap()).unwrap_err().ends_with("is not a file"));
    }

    // The backup rules and the installer name the same places.
    #[test]
    fn the_installer_and_the_backup_rules_name_the_same_places() {
        let b = Boxes::at(PathBuf::from("/home/u"), "PRODUCT_ID", PathBuf::new(), PathBuf::new());
        let rel = |p: PathBuf| p.strip_prefix("/home/u").unwrap().display().to_string();
        let installer = include_str!("../../overlay/usr/sbin/installer");
        assert!(installer.contains(&format!("$HOME/{}", rel(b.exports()).replace("PRODUCT_ID", "$PRODUCT_ID"))));
        let rules = include_str!("../data/backup.rules");
        for p in [b.box_home().parent().unwrap().to_path_buf(), b.exports().parent().unwrap().to_path_buf()] {
            assert!(rules.lines().any(|l| l == format!("exclude /home/*/{}", rel(p.clone()))), "{}", p.display());
        }
        assert!(!rules.contains(".config"));
    }
}
