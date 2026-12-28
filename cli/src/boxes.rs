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
//!   the end of the PATH (`/etc/profile.d/zz-boxes.sh`, by the installer);
//! - `~/.local/share/PRODUCT_ID/boxes/deb.state`: which container is the box, and its commands
//!   (`State`);
//! - `~/.config/PRODUCT_ID/deb.list`: what was asked for, one package per line. It is what
//!   `rang box reset` puts back; of all these a backup needs only this one and the next;
//! - `~/.config/PRODUCT_ID/deb-repos`: the repositories of `rang repo` (`repo`).
//!
//! A box is a convenience and no protection: it sees the whole home, at its own path, and
//! what is installed in it runs as the account. The plan says so before the box is made.
//!
//! Which container is ours, its label says, not its name: one without the label is never
//! touched, and stops the request (`look`). A name does not say either that a box is complete:
//! the state file has the id of the one that is.
//!
//! `rang box reset deb` makes the box anew. The old one is set aside under another name until
//! the new one has everything the list names and its commands are exported. Then the state file
//! is replaced, in one step, and only then the old one is removed. Wherever a reset stops, that
//! file tells the next request what to do, after its question (`settle`): with the id of the old
//! box in it, the reset is undone; with that of the new one, it is finished. It deletes the
//! container and its image, and no file of the home: the box's own home stays too.
use crate::agent::json_string;
use crate::pkg::{self, Io, Lock, LockError};
use crate::sub;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

mod repo;
pub use repo::{man as man_repo, run as run_repo};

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
/// A download, and the set-up of the box, are given up when nothing has moved for this long:
/// less than `LEAST` bytes. A slow line goes on; a server that is there and says nothing does
/// not (F125: podman would wait for it without an end, and apt-get for hours).
const STILL: Duration = Duration::from_secs(600);
const LEAST: u64 = 64 << 10;
/// More than any answer of podman that is read here has.
const OUTPUT: usize = 16 << 20;
/// The package lists of the box are fetched again when they are older (D05.3: once a day).
const LISTS_AGE: Duration = Duration::from_secs(24 * 3600);
/// Every package that is installed in the box, one per line, with its state.
const INSTALLED: &[&str] = &["exec", BOX, "dpkg-query", "-W", "-f", "${db:Status-Status} ${Package}\\n"];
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
    s += "\\fBrang box reset deb\\fR makes the box of \\fBao \\-\\-deb\\fR anew, with the newest image. It says what goes and asks first: the box with everything that was installed or changed in it by hand, and the programs that run in it. It puts back the packages of ~/.config/\\fIproduct id\\fR/deb.list, and their commands. It touches no file of the home, and the box's own home, with the settings of its programs, stays as well: delete ~/.local/share/\\fIproduct id\\fR/boxes/deb\\-home yourself if you want it empty. It needs the network. The old box is kept until the new one is complete and its commands are exported, and is put back, with its commands, when anything before that fails. When a reset is interrupted, by a power cut too, the next \\fBao \\-\\-deb\\fR or \\fBrang box reset deb\\fR says so and asks; then it undoes the reset, or finishes it if the new box was complete.\n";
    s += ".PP\n";
    s += "Both commands know their box by a label it has from the start (\\fIproduct id\\fR.box), not by its name. A container that somebody made with the name deb or deb.before\\-reset is never touched: both commands then refuse, until it has another name (\\fBpodman rename\\fR).\n";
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
pub(crate) fn commands_in(files: &str) -> BTreeMap<String, String> {
    files
        .lines()
        .filter_map(|f| {
            let name = BIN_DIRS.iter().find_map(|d| f.strip_prefix(d))?;
            valid_command(name).then(|| (name.to_string(), f.to_string()))
        })
        .collect()
}

/// The script of an exported command. distrobox would offer to make a box that is missing,
/// from an image of its own choice, and would enter one that is not ours: that is looked at
/// first. A box that does not run is started by a call of its own, with a directory of its own:
/// distrobox waits for the end of the start on a named pipe in its cache directory, called after
/// the box, and of two that start one box at once with one pipe each takes lines of the other's,
/// until one of them waits for ever (F125).
fn script(name: &str, path: &str, label: &str) -> String {
    format!(
        "#!/bin/sh\n{MARK}: {path} of the box {BOX}. rang box reset {BOX} writes it again.\n\
         case $(podman ps -a --filter 'name=^{BOX}$' --filter 'label={label}' --format '{{{{.State}}}}') in\n\
         '') echo \"{name}: the box {BOX} is not there: rang box reset {BOX} makes it again\" >&2; exit 127 ;;\n\
         running) ;;\n\
         *) d=$(mktemp -d) && XDG_CACHE_HOME=$d distrobox enter --no-workdir --name {BOX} -- true </dev/null >&2; s=$?; rm -rf \"$d\"; [ $s = 0 ] || exit $s ;;\n\
         esac\n\
         exec distrobox enter --name {BOX} -- {path} \"$@\"\n"
    )
}

/// The path in the box of an exported command, if the file is a script of ours.
fn ours(file: &Path) -> Option<String> {
    if !file.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return None;
    }
    let text = std::fs::read_to_string(file).ok()?;
    text.lines().nth(1)?.strip_prefix(MARK)?.strip_prefix(": ")?.split(' ').next().map(str::to_string)
}

/// Exported commands: name, and path in the box.
type Commands = BTreeMap<String, String>;

/// What the state file says. It is written in one step, so it is always whole.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct State {
    /// The id of the container that is the complete box; empty before there is one.
    id: String,
    commands: Commands,
}

impl State {
    /// The id in the first line, then the path of each command.
    fn parse(text: &str) -> State {
        let (id, paths) = text.split_once('\n').unwrap_or((text, ""));
        State { id: id.trim().to_string(), commands: commands_in(paths) }
    }
    fn text(&self) -> String {
        std::iter::once(&self.id).chain(self.commands.values()).map(|l| format!("{l}\n")).collect()
    }
}

/// What is there: our containers under the two names, by their ids, and the state.
#[derive(Debug, Default)]
struct Found {
    new: Option<String>,
    old: Option<String>,
    state: Option<State>,
}

impl Found {
    /// The complete box: the one the state names. Without a state file (deleted by hand: it is
    /// there before a box is), the one that was set aside, or else the only one.
    fn good(&self) -> Option<&String> {
        match &self.state {
            Some(s) => [&self.new, &self.old].into_iter().flatten().find(|c| **c == s.id).or(self.old.as_ref()),
            None => self.old.as_ref().or(self.new.as_ref()),
        }
    }
    /// What an interrupted request left to do, for the plan and as done; `None`: nothing.
    fn left(&self) -> Option<(&'static str, &'static str)> {
        match (self.good(), &self.new, &self.old) {
            (None, Some(_), _) => Some(("the box an interrupted request left half made goes first", "the half made box was removed")),
            (Some(g), _, Some(old)) if g == old => Some(("a reset was interrupted: it is undone first; the box it had set aside comes back, and a half made new one goes", "the interrupted reset was undone")),
            (Some(_), _, Some(_)) => Some(("a reset was interrupted at its end: it is finished first; the old box it had set aside goes", "the interrupted reset was finished")),
            _ => None,
        }
    }
}

/// The free MiB in the output of `df -Pk <directory>`: the field before the percentage.
fn free_mib(df: &str) -> Option<u64> {
    let f: Vec<&str> = df.lines().last()?.split_whitespace().collect();
    let at = f.iter().position(|w| w.ends_with('%'))?;
    Some(f.get(at.checked_sub(1)?)?.parse::<u64>().ok()? / 1024)
}

/// Of a change that is in place: `Err` if it is not known to be safely on the disk too. That is
/// no failed change: nothing may be put back for it, and nothing it replaces removed.
pub(crate) type Synced = Result<(), String>;

/// Opens a directory, and makes it before if it is not there. One that cannot be opened cannot
/// be synced later: this comes before any change in it.
fn open_dir(dir: &Path) -> Result<std::fs::File, String> {
    std::fs::create_dir_all(dir).and_then(|_| std::fs::File::open(dir)).map_err(|e| format!("cannot open {}: {e}", dir.display()))
}

fn sync_dir(dir: &std::fs::File, path: &Path) -> Synced {
    #[cfg(test)]
    tests::sync_fails(dir, path)?;
    dir.sync_all().map_err(|e| format!("{} cannot be synced: {e}", path.display()))
}

/// Writes `bytes` to `path` in one step, with the mode `mode`. `Err`: `path` is as it was. When
/// it is `Synced`, what is done after it cannot get to the disk before it, whenever the power goes.
pub(crate) fn write(path: &Path, bytes: &[u8], mode: u32) -> Result<Synced, String> {
    let dir = path.parent().unwrap_or(Path::new("/"));
    let open = open_dir(dir)?;
    let new = dir.join(format!(".new-{}", std::process::id()));
    let done = std::fs::write(&new, bytes)
        .and_then(|_| std::fs::set_permissions(&new, std::fs::Permissions::from_mode(mode)))
        .and_then(|_| std::fs::File::open(&new)?.sync_all())
        .and_then(|_| std::fs::rename(&new, path));
    if let Err(e) = done {
        let _ = std::fs::remove_file(&new);
        return Err(format!("cannot write {}: {e}", path.display()));
    }
    Ok(sync_dir(&open, dir))
}

/// The bytes the process `pid` and its children have read: podman does its work in a child.
/// Nearly all that `podman pull` reads comes from the network. `None` if it cannot be known.
fn bytes_read(pid: u32) -> Option<u64> {
    let of = |p: u32| std::fs::read_to_string(format!("/proc/{p}/io")).ok()?.lines().find_map(|l| l.strip_prefix("rchar: ")?.parse::<u64>().ok());
    // The parent is the second field after the name, which is in parentheses.
    let parent = |p: u32| std::fs::read_to_string(format!("/proc/{p}/stat")).ok()?.rsplit_once(')')?.1.split_whitespace().nth(1)?.parse::<u32>().ok();
    let all = std::fs::read_dir("/proc").ok()?.flatten().filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok());
    all.filter(|p| *p == pid || parent(*p) == Some(pid)).map(of).sum()
}

/// What the module works with: the places of the account, and the two programs.
struct Boxes {
    home: PathBuf,
    /// `~/.local/share/PRODUCT_ID`
    data: PathBuf,
    /// `~/.config/PRODUCT_ID/deb.list`
    list: PathBuf,
    /// `~/.config/PRODUCT_ID/deb-repos`
    repos: PathBuf,
    /// `~/.local/state/PRODUCT_ID/software.log`
    log: PathBuf,
    podman: PathBuf,
    distrobox: PathBuf,
    /// sync(1).
    sync: PathBuf,
    /// The label our box has from its creation on, whatever its name.
    label: String,
    /// `STILL`
    still: Duration,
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
        let config = home.join(".config").join(id);
        Boxes {
            data: home.join(".local/share").join(id),
            list: config.join("deb.list"),
            repos: config.join("deb-repos"),
            log: home.join(".local/state").join(id).join("software.log"),
            label: format!("{id}.box={BOX}"),
            home,
            podman,
            distrobox,
            sync: PathBuf::from("sync"),
            still: STILL,
        }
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
    fn state_file(&self) -> PathBuf {
        self.data.join("boxes/deb.state")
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
        sub::status(&mut self.command(program, args), limit) == Some(true)
    }
    fn command(&self, program: &Path, args: &[&str]) -> Command {
        let mut c = Command::new(program);
        c.args(args).current_dir(&self.home).env("PWD", &self.home);
        match std::io::stderr().as_fd().try_clone_to_owned() {
            Ok(fd) => c.stdout(fd),
            Err(_) => c.stdout(Stdio::null()),
        };
        c
    }
    /// Runs `c` for as long as `size`, which gets its process id, moves; what cannot be measured
    /// counts as moving.
    fn while_it_moves(&self, mut c: Command, size: &dyn Fn(u32) -> Option<u64>) -> bool {
        let (mut seen, mut moved, mut asked) = (0, Instant::now(), Instant::now());
        let mut still = false;
        let done = sub::status_while(&mut c, LONG, &mut |pid| {
            if asked.elapsed() < self.still / 20 {
                return true;
            }
            match size(pid) {
                Some(n) if n.abs_diff(seen) < LEAST => {}
                n => (seen, moved) = (n.unwrap_or(0), Instant::now()),
            }
            asked = Instant::now();
            still = moved.elapsed() >= self.still;
            !still
        });
        if still {
            eprintln!("ao: nothing has moved for {} minutes: stopped", self.still.as_secs() / 60);
        }
        done == Some(true)
    }
    fn podman(&self, args: &[&str]) -> bool {
        self.run(&self.podman, args, LONG)
    }
    /// What a podman command prints, all of it, if it succeeds.
    fn ask(&self, args: &[&str]) -> Option<String> {
        let mut c = Command::new(&self.podman);
        c.args(args).current_dir(&self.home).stdin(Stdio::null()).stderr(Stdio::null());
        sub::capture(&mut c, OUTPUT, SHORT).filter(|(ok, out)| *ok && out.len() <= OUTPUT).map(|(_, out)| String::from_utf8_lossy(&out).into_owned())
    }

    /// Looks at what is there, and changes nothing. A container that has one of the two names
    /// and not our label is somebody's own: the request ends there.
    fn look(&self) -> Result<Found, String> {
        let mut c = Command::new(&self.podman);
        let key = self.label.split('=').next().unwrap_or("");
        c.args(["ps", "-a", "--no-trunc", "--format", &format!("{{{{.ID}}}} {{{{.Names}}}} {{{{.Label \"{key}\"}}}}")]).current_dir(&self.home).stdin(Stdio::null());
        let Some((true, out)) = sub::capture(&mut c, OUTPUT, SHORT) else {
            return Err("podman does not work for this account (what it says is above); nothing was changed".to_string());
        };
        let mut found = Found::default();
        for line in String::from_utf8_lossy(&out).lines() {
            let w: Vec<&str> = line.split_whitespace().collect();
            let place = match w.get(1) {
                Some(&BOX) => &mut found.new,
                Some(&OLD) => &mut found.old,
                _ => continue,
            };
            if w.get(2) != Some(&BOX) {
                return Err(format!("the container {} was not made by ao, and is left alone: give it another name (podman rename {} <name>), and ask again; nothing was changed", w[1], w[1]));
            }
            *place = Some(w[0].to_string());
        }
        found.state = match std::fs::read_to_string(self.state_file()) {
            Ok(t) => Some(State::parse(&t)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("cannot read {}: {e}; nothing was changed", self.state_file().display())),
        };
        // The commands that will be written again: a file of somebody's own is found now.
        self.foreign(&found.state.clone().unwrap_or_default().commands).map_err(|e| format!("{e}; nothing was changed"))?;
        Ok(found)
    }

    /// Brings what `look` found to the plain case, one complete box called `deb` that the state
    /// names, or none; and returns the state. The request was agreed to. It goes by ids, and each
    /// step leaves something this can go on from. The state is written again even if it is right:
    /// the request that wrote it may not have got it to the disk, and it has to be there before a
    /// box is removed, here or later.
    fn settle(&self, found: &Found) -> Result<State, String> {
        let state = State { id: found.good().cloned().unwrap_or_default(), commands: found.state.clone().map_or_else(|| self.exported(), |s| s.commands) };
        self.ready(&state)?;
        self.record(&state)?.map_err(|e| format!("{e}; no box was removed"))?;
        let good = found.good();
        for id in [&found.new, &found.old].into_iter().flatten().filter(|c| Some(*c) != good) {
            self.remove(id)?;
        }
        if good.is_some() && good == found.old.as_ref() && !self.podman(&["rename", &state.id, BOX]) {
            return Err(format!("the box set aside by a reset cannot get its name back: podman rename {OLD} {BOX}"));
        }
        Ok(state)
    }

    /// Removes a container, with the unnamed volumes that are only its own, and its image if a
    /// newer one took its name and nothing else uses it: podman refuses then. A directory of the
    /// home that the container saw is no part of it.
    fn remove(&self, id: &str) -> Result<(), String> {
        let image = self.ask(&["container", "inspect", "--format", "{{.Image}}", id]).map(|i| i.trim().to_string());
        if !self.podman(&["rm", "--force", "--volumes", "--time", "2", id]) {
            return Err(format!("the container {} cannot be removed (podman says why above); the next request tries again", id.get(..12).unwrap_or(id)));
        }
        let nameless = self.ask(&["images", "--quiet", "--no-trunc", "--filter", "dangling=true"]).unwrap_or_default();
        if let Some(image) = image.filter(|i| !i.is_empty() && nameless.lines().any(|l| l.ends_with(i.as_str()))) {
            self.ask(&["rmi", &image]);
        }
        Ok(())
    }

    fn room(&self) -> Result<(), String> {
        let mut c = Command::new("df");
        c.arg("-Pk").arg(&self.home).stdin(Stdio::null());
        match sub::capture(&mut c, 1 << 16, SHORT).and_then(|(_, out)| free_mib(&String::from_utf8_lossy(&out))) {
            Some(free) if free < ROOM_MIB => Err(format!("a new box needs {ROOM_MIB} MiB of free disk, and {free} MiB are free; nothing was changed")),
            _ => Ok(()),
        }
    }

    /// Gets the image, the first thing that needs the network and before anything new is made.
    /// `done`: what `settle` had to do before.
    fn pull(&self, done: Option<&str>, io: &mut Io) -> Result<(), String> {
        io.say(&format!("ao: downloading {IMAGE}; ^C stops it, and so do {} minutes without anything arriving", STILL.as_secs() / 60));
        if self.while_it_moves(self.command(&self.podman, &["pull", IMAGE]), &bytes_read) {
            return Ok(());
        }
        Err(format!("{IMAGE} cannot be downloaded (podman says why above): a new box needs the network; {}", done.map_or("nothing was changed".to_string(), |d| format!("{d}, and nothing else was changed"))))
    }

    /// Makes the box and has distrobox set it up, which installs what it needs in there.
    fn make(&self, io: &mut Io) -> Result<(), String> {
        let home = self.box_home();
        std::fs::create_dir_all(&home).map_err(|e| format!("cannot make {}: {e}", home.display()))?;
        let home = home.to_string_lossy();
        let _ = std::fs::remove_file(self.lists_stamp());
        if !self.run(&self.distrobox, &["create", "--yes", "--no-entry", "--name", BOX, "--image", IMAGE, "--home", &home, "--additional-flags", &format!("--label {}", self.label)], LONG) {
            return Err("distrobox cannot make the box (what it says is above)".to_string());
        }
        io.say("ao: setting up the box: it downloads about 130 MB of packages, and the line \"Installing basic packages\" stands still until they are installed");
        self.start()
    }

    /// Starts the box if it is not running, and waits until it is set up. As in `script`, with a
    /// directory of its own for the pipe distrobox waits on: a person may start the box at the
    /// same time, and what a killed request started goes on.
    fn start(&self) -> Result<(), String> {
        let made = sub::capture(Command::new("mktemp").arg("-d"), OUTPUT, SHORT).filter(|(ok, _)| *ok).and_then(|(_, d)| String::from_utf8(d).ok());
        let dir = PathBuf::from(made.ok_or("mktemp cannot make a directory")?.trim_end());
        let mut c = self.command(&self.distrobox, &["enter", "--no-workdir", "--name", BOX, "--", "true"]);
        c.env("XDG_CACHE_HOME", &dir);
        // The box grows with all that is downloaded and unpacked in it.
        let started = self.while_it_moves(c, &|_| self.ask(&["container", "inspect", "--size", "--format", "{{.SizeRw}}", BOX])?.trim().parse().ok());
        let _ = std::fs::remove_dir_all(&dir);
        if started {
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
                // Lost, it costs one more update.
                let _ = write(&stamp, b"", 0o644)?;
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

    /// The scripts of ours that are in the export directory.
    fn exported(&self) -> Commands {
        let files = std::fs::read_dir(self.exports()).into_iter().flatten().flatten();
        files.filter_map(|e| Some((e.file_name().into_string().ok()?, ours(&e.path())?))).collect()
    }

    /// `Err` if a file that is not ours has the name of one of the commands.
    fn foreign(&self, commands: &Commands) -> Result<(), String> {
        match commands.keys().map(|n| self.exports().join(n)).find(|f| f.symlink_metadata().is_ok() && ours(f).is_none()) {
            Some(f) => Err(format!("{} was not written by ao and has the name of a command of the box: move it away, and ask again", f.display())),
            None => Ok(()),
        }
    }

    /// The commands of the packages in `list` that are in the box, by package. One that is not
    /// (its file was missing at a reset, or it was removed by hand) has none: the list of
    /// everything that is installed says so. A question the box does not answer is an error.
    fn commands(&self, list: &List) -> Result<BTreeMap<String, Commands>, String> {
        let failed = |what: &str| format!("the box does not say {what} (dpkg-query failed)");
        let all = self.ask(INSTALLED).ok_or_else(|| failed("which packages it has"))?;
        let there = |n: &String| all.lines().any(|l| l.strip_prefix("installed ") == Some(n));
        list.keys().filter(|n| there(n)).map(|n| Ok((n.clone(), commands_in(&self.ask(&["exec", BOX, "dpkg-query", "-L", n]).ok_or_else(|| failed(&format!("which files {n} has")))?)))).collect()
    }

    /// Makes the export directory hold the scripts of `commands` and no other of ours. All of them
    /// are in place also when they cannot be synced.
    fn publish(&self, commands: &Commands) -> Result<Synced, String> {
        self.foreign(commands)?;
        let open = open_dir(&self.exports())?;
        let mut synced = Ok(());
        for (name, path) in commands {
            synced = synced.and(write(&self.exports().join(name), script(name, path, &self.label).as_bytes(), 0o755)?);
        }
        for name in self.exported().into_keys().filter(|n| !commands.contains_key(n)) {
            let file = self.exports().join(name);
            std::fs::remove_file(&file).map_err(|e| format!("cannot remove {}: {e}", file.display()))?;
        }
        Ok(synced.and(sync_dir(&open, &self.exports())))
    }

    /// What would stop `record`, as far as it can be known before anything is changed.
    fn ready(&self, state: &State) -> Result<(), String> {
        self.foreign(&state.commands)?;
        open_dir(&self.exports())?;
        open_dir(&self.data.join("boxes")).map(|_| ())
    }

    /// Publishes the commands of `state`, and then writes it. `Err`: the state file is as it was.
    fn record(&self, state: &State) -> Result<Synced, String> {
        self.publish(&state.commands)??;
        write(&self.state_file(), state.text().as_bytes(), 0o600)
    }

    /// Publishes the commands of `list`, and makes `id` the box: the last thing that can fail.
    /// Returns the new state, the commands of the packages `of`, and whether it is on the disk.
    /// `Err`: the state is still `was`, and the scripts are its own again.
    fn commit(&self, id: &str, list: &List, of: &[String], was: &State) -> Result<(State, Vec<String>, Synced), String> {
        let by_package = self.commands(list)?;
        let asked = of.iter().filter_map(|n| by_package.get(n)).flat_map(|c| c.keys().cloned()).collect();
        let state = State { id: id.to_string(), commands: by_package.into_values().flatten().collect() };
        self.ready(&state)?;
        match self.record(&state) {
            Ok(synced) => Ok((state, asked, synced)),
            Err(e) => Err(match self.publish(&was.commands) {
                Ok(_) => e,
                Err(e2) => format!("{e}; and the commands may not be as they were: {e2}"),
            }),
        }
    }

    /// Makes a new box with `words` in it and the commands of `list`, in place of the one `was`
    /// names, if any. When it fails that one is back, with its commands. It is removed last, and
    /// not by this request if the new state is not known to be on the disk.
    fn replace(&self, was: &State, words: &[String], list: &List, io: &mut Io) -> Result<(State, Vec<String>), String> {
        let old = !was.id.is_empty();
        let names: Vec<String> = list.keys().cloned().collect();
        let done = (|| {
            if old && !(self.podman(&["stop", "--time", "2", &was.id]) && self.podman(&["rename", &was.id, OLD])) {
                return Err("the old box cannot be set aside (podman says why above)".to_string());
            }
            self.make(io)?;
            if !self.repos()?.is_empty() {
                self.put_repos(None)?;
            }
            self.install(words, io)?;
            let id = self.look()?.new.ok_or("the new box is gone")?;
            // The files of the new box have to be on the disk before the state names it.
            if !self.run(&self.sync, &[], LONG) {
                return Err("the new box cannot be written to the disk (sync failed)".to_string());
            }
            self.commit(&id, list, &names, was)
        })();
        let (state, commands, synced) = match done {
            Ok(new) => new,
            Err(e) => {
                let after = match self.look().and_then(|f| self.settle(&f)) {
                    Ok(_) if old => "the old box is back, as it was".to_string(),
                    Ok(_) => "the new box was removed again".to_string(),
                    Err(e) => format!("and what is left is not in order: {e}"),
                };
                return Err(format!("{e}; {after}"));
            }
        };
        synced.map_err(|e| format!("the new box is in place, with its commands, but it is not known to be safely on the disk ({e}); no box was removed, and the next request goes on from here"))?;
        if old {
            self.remove(&was.id).map_err(|e| format!("the new box is ready, but {e}"))?;
        }
        Ok((state, commands))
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
        let found = self.look()?;
        let there = found.good().is_some();
        let mut list = self.read_list()?;
        self.repos().map_err(|e| format!("{e}; nothing was changed"))?;
        let asked: Vec<&str> = a.names.iter().chain(&a.files).map(String::as_str).collect();
        io.say(&format!("ao: route deb: {}", asked.join(" ")));
        if let Some((plan, _)) = found.left() {
            io.say(&format!("ao: plan: {plan}"));
        }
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
        let mut state = self.settle(&found)?;
        if there {
            self.start()?;
        } else {
            self.pull(found.left().map(|(_, done)| done), io)?;
            state = self.replace(&state, &back, &list, io)?.0;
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
        let names: Vec<String> = a.names.iter().chain(new.iter().map(|(_, name)| name)).cloned().collect();
        for (i, name) in names.iter().enumerate() {
            list.insert(name.clone(), i >= a.names.len());
        }
        let done = done.and_then(|_| self.commit(&state.id, &list, &names, &state).map_err(|e| format!("installed in the box, but not recorded, and its commands are not exported: {e}")));
        let (commands, synced) = match done {
            Ok((_, commands, synced)) => (commands, synced),
            Err(e) => {
                for (copy, _) in &new {
                    let _ = std::fs::remove_file(copy);
                }
                return Err(e.into());
            }
        };
        for (copy, name) in new {
            std::fs::rename(&copy, self.file_of(&name)).map_err(|e| format!("cannot keep the file of {name}: {e}"))?;
        }
        synced.and(write(&self.list, list_text(&list).as_bytes(), 0o644)?).map_err(|e| format!("{} installed in the box, with the commands, but it is not known to be safely on the disk ({e}); the same request again makes sure of it", names.join(" ")))?;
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
        let found = self.look()?;
        let there = found.good().is_some();
        let list = self.read_list()?;
        if !there && list.is_empty() {
            return Err(format!("there is no box {BOX}; ao --deb makes it").into());
        }
        let (words, missing) = self.words(&list);
        if let Some((plan, _)) = found.left() {
            io.say(plan);
        }
        if there {
            io.say(&format!("goes: the box {BOX}, with everything that was installed or changed in it by hand; programs that run in it are ended"));
        }
        let names: Vec<&str> = list.keys().map(String::as_str).filter(|n| !missing.iter().any(|m| m == n)).collect();
        io.say(&format!("comes: a new box from {IMAGE}, with the packages of {}: {}", self.list.display(), if names.is_empty() { "none".to_string() } else { names.join(" ") }));
        self.say_missing(&missing, io);
        self.repos().map_err(|e| format!("{e}; nothing was changed"))?;
        let repos = self.repo_names()?;
        if !repos.is_empty() {
            io.say(&format!("comes: the repositories of rang repo: {}", repos.join(" ")));
        }
        io.say(&format!("stays: every file of your home, and the settings of the box's programs in {}", self.box_home().display()));
        self.room()?;
        io.confirm_as("rang box", yes).map_err(Failed::Said)?;
        let state = self.settle(&found)?;
        self.pull(found.left().map(|(_, done)| done), io)?;
        let (_, commands) = self.replace(&state, &words, &list, io)?;
        io.say(&format!("rang box: the box {BOX} is new; its commands: {}", if commands.is_empty() { "none".to_string() } else { commands.join(" ") }));
        if io.json {
            let _ = writeln!(io.out, "{{\"ok\":true,\"verb\":\"reset\",\"box\":\"{BOX}\",\"packages\":[{}],\"missing\":{},\"commands\":{}}}", names.iter().map(|n| json_string(n)).collect::<Vec<_>>().join(","), pkg::json_names(&missing), pkg::json_names(&commands));
        }
        Ok(())
    }

    /// `rang box list`: the boxes distrobox made for this account, and ours with its packages.
    fn show(&self, io: &mut Io) -> Result<(), Failed> {
        let ours = self.look().map(|f| f.new.is_some());
        let rows = self.ask(&["ps", "-a", "--filter", "label=manager=distrobox", "--format", "{{.Names}}\t{{.Status}}\t{{.Image}}"]).ok_or("podman does not work for this account: podman ps says why".to_string())?;
        let packages: Vec<String> = self.read_list()?.into_keys().collect();
        let mut objects = Vec::new();
        for row in rows.lines() {
            let mut f = row.split('\t').map(str::trim);
            let (name, status, image) = (f.next().unwrap_or(""), f.next().unwrap_or(""), f.next().unwrap_or(""));
            let own: &[String] = if name == BOX && ours == Ok(true) { &packages } else { &[] };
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
    use std::os::unix::fs::MetadataExt;

    pub(super) fn args(v: &[&str]) -> Vec<String> {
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
    /// what they are asked.
    pub(super) struct Fake {
        pub(super) dir: PathBuf,
        pub(super) b: Boxes,
    }
    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
    impl Fake {
        pub(super) fn new(test: &str) -> Fake {
            let dir = std::env::temp_dir().join(format!("boxes-{test}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("home")).unwrap();
            std::fs::write(dir.join("containers"), "").unwrap();
            // `containers` has a line per container: id, name, label. `full` has the ids of those a
            // package was installed in. A program fails when `fail` holds the start of its words,
            // or when it is the call `dead` or a later one (what a kill leaves behind). It stands
            // still when `hang` holds the start of its words.
            let head = format!(
                "#!/bin/sh\ncd '{}'\nn=${{0##*/}}\necho \"$n $*\" >> log; echo >> calls\n\
                 if [ -s fail ]; then f=$(cat fail); case \"$n $*\" in \"$f\"*) exit 1 ;; esac; fi\n\
                 if [ -s hang ]; then h=$(cat hang); case \"$n $*\" in \"$h\"*) exec sleep 60 ;; esac; fi\n\
                 if [ -s dead ] && [ $(wc -l < calls) -ge $(cat dead) ]; then exit 1; fi\n",
                dir.display()
            );
            let podman = "case $1 in ps) cat containers ;; images) echo sha256:old-image ;;\n\
                          rm) for l; do :; done; awk -v c=\"$l\" '$1 != c && $2 != c' containers > new; mv new containers ;;\n\
                          rename) awk -v c=\"$2\" -v n=\"$3\" '$1 == c || $2 == c { $2 = n } 1' containers > new; mv new containers ;;\n\
                          container) case \"$*\" in *--size*) echo 850000000 ;; *) echo old-image ;; esac ;;\n\
                          exec) case \"$*\" in *dpkg-deb*) sed -n 's/^Package: //p' \"$5\" ;; *'dpkg-query -W'*) echo installed hello; echo installed tool; echo config-files left ;;\n\
                          *'-L hello') echo /usr/bin/hello ;; *'-L tool') echo /usr/bin/tool ;; *' deb sh') cat > script ;; *' install -- '*) awk '$2 == \"deb\" { print $1 }' containers >> full ;; esac ;; esac\n";
            let distrobox = "[ $1 != enter ] || echo \"$XDG_CACHE_HOME\" >> pipes\n[ $1 != create ] || { echo >> made; l=; case \"$*\" in *'--additional-flags --label pid.box=deb') l=deb ;; esac; echo \"box$(wc -l < made | tr -d ' ') deb $l\" >> containers; }\n";
            for (name, body) in [("podman", podman), ("distrobox", distrobox), ("sync", "")] {
                // `cp` writes the file that is run: a file this process had open for writing may be
                // busy, by the child of another test (as with the lock, in `call`).
                std::fs::write(dir.join("text"), format!("{head}{body}")).unwrap();
                let made = Command::new("sh").current_dir(&dir).args(["-c", "cp text \"$1\" && chmod 755 \"$1\"", "sh", name]).status();
                assert!(made.unwrap().success());
            }
            let mut b = Boxes::at(dir.join("home"), "pid", dir.join("podman"), dir.join("distrobox"));
            b.sync = dir.join("sync");
            Fake { dir, b }
        }
        pub(super) fn fail(&self, words: &str) {
            std::fs::write(self.dir.join("fail"), words).unwrap();
        }
        /// From which call on, counted from now, every program fails; 0: none does.
        fn dies_at(&self, call: usize) {
            let _ = std::fs::remove_file(self.dir.join("calls"));
            std::fs::write(self.dir.join("dead"), if call == 0 { String::new() } else { call.to_string() }).unwrap();
        }
        /// The containers: `<id> <name> <label>` each.
        pub(super) fn names(&self) -> String {
            std::fs::read_to_string(self.dir.join("containers")).unwrap()
        }
        fn put(&self, containers: &str) {
            std::fs::write(self.dir.join("containers"), containers).unwrap();
        }
        /// Whether the packages of the list were installed in the container `id`.
        fn full(&self, id: &str) -> bool {
            std::fs::read_to_string(self.dir.join("full")).is_ok_and(|t| t.lines().any(|l| l == id))
        }
        pub(super) fn log(&self) -> String {
            let l = std::fs::read_to_string(self.dir.join("log")).unwrap_or_default();
            let _ = std::fs::remove_file(self.dir.join("log"));
            l
        }
        /// `ao --deb` or, without words, `rang box reset deb`: exit status, stdout, stderr.
        pub(super) fn call(&self, deb: &[&str], yes: bool) -> (u8, String, String) {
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
        assert_eq!((code, err.as_str(), f.names().as_str()), (0, "", "box1 deb deb\n"));
        assert!(out.ends_with("log in again\n") && out.contains("its commands: hello\n"), "{out}");
        assert!(f.log().contains(&format!("distrobox create --yes --no-entry --name deb --image {IMAGE} --home {} --additional-flags --label pid.box=deb\n", f.b.box_home().display())));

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
    fn a_download_or_a_set_up_that_stands_still_is_given_up() {
        let mut f = Fake::new("still");
        assert_eq!(f.call(&["hello"], true).0, 0);
        f.b.still = Duration::from_millis(400);
        for (hang, says) in [("podman pull", "needs the network; nothing was changed"), ("distrobox enter", "the old box is back, as it was")] {
            std::fs::write(f.dir.join("hang"), hang).unwrap();
            let t = Instant::now();
            let (code, _, err) = f.call(&[], true);
            assert!(code == 1 && err.contains(says) && t.elapsed() < Duration::from_secs(30), "{:?}: {err}", t.elapsed());
            assert_eq!((f.names().as_str(), f.exports()), ("box1 deb deb\n", vec!["hello".to_string()]));
        }
        // As long as it moves, or nobody can say whether it does, it goes on.
        let mut n = 0u64;
        let size = std::cell::RefCell::new(|| { n += LEAST; n });
        for size in [&(|_: u32| Some(size.borrow_mut()())) as &dyn Fn(u32) -> Option<u64>, &|_| None] {
            let mut c = Command::new("sleep");
            c.arg("1");
            assert!(f.b.while_it_moves(c, size));
        }
        // Of a process of its own: the children of this one are those of every test. What `cat` read is
        // its parent's once it has ended, and that one, a child of `sh`, waits for a line.
        let file = f.dir.join("big");
        std::fs::write(&file, vec![0; LEAST as usize]).unwrap();
        let mut c = Command::new("sh");
        c.args(["-c", "(cat \"$1\" > /dev/null; echo; read -r x); :", "sh"]).arg(&file).stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut c = c.spawn().unwrap();
        std::io::Read::read_exact(c.stdout.as_mut().unwrap(), &mut [0]).unwrap();
        let read = bytes_read(c.id());
        drop(c.stdin.take());
        c.wait().unwrap();
        assert!(read >= Some(LEAST) && bytes_read(u32::MAX) == Some(0), "{read:?}");
    }

    #[test]
    fn every_start_of_the_box_has_a_pipe_of_its_own() {
        // F125: distrobox waits on a pipe in its cache directory, called after the box.
        let f = Fake::new("pipe");
        assert_eq!(f.call(&["hello"], true).0, 0);
        let pipes = std::fs::read_to_string(f.dir.join("pipes")).unwrap();
        assert!(pipes.lines().count() == 1 && pipes.starts_with(std::env::temp_dir().to_str().unwrap()) && !Path::new(pipes.trim_end()).exists(), "{pipes}");
        // Two exported commands at once, in a box that is stopped, and then in one that runs.
        for (state, starts) in [("exited", 2), ("running", 0)] {
            for (name, text) in [("podman", format!("echo {state}")), ("distrobox", "case \"$*\" in *' -- true') echo \"$XDG_CACHE_HOME\" >> starts; echo out; sleep 0.3 ;; *) echo \"$XDG_CACHE_HOME $*\" ;; esac".to_string())] {
                std::fs::write(f.dir.join("text"), format!("#!/bin/sh\ncd '{}'\n{text}\n", f.dir.display())).unwrap();
                assert!(Command::new("sh").current_dir(&f.dir).args(["-c", "cp text new && mv new \"$1\"&& chmod 755 \"$1\"", "sh", name]).status().unwrap().success());
            }
            let _ = std::fs::remove_file(f.dir.join("starts"));
            let path = format!("{}:{}", f.dir.display(), std::env::var("PATH").unwrap());
            let two: Vec<_> = (0..2).map(|_| Command::new("sh").arg(f.b.exports().join("hello")).arg("a b").env("PATH", &path).env("XDG_CACHE_HOME", "/the/persons/own").stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap()).collect();
            for c in two {
                let o = c.wait_with_output().unwrap();
                assert_eq!((o.status.code(), String::from_utf8(o.stdout).unwrap().as_str()), (Some(0), "/the/persons/own enter --name deb -- /usr/bin/hello a b\n"));
            }
            let dirs = std::fs::read_to_string(f.dir.join("starts")).unwrap_or_default();
            let own: std::collections::BTreeSet<&str> = dirs.lines().filter(|d| *d != "/the/persons/own" && !Path::new(d).exists()).collect();
            assert_eq!(own.len(), starts, "{state}: {dirs}");
        }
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
        write(&f.b.exports().join("stale"), script("stale", "/usr/bin/stale", &f.b.label).as_bytes(), 0o755).unwrap().unwrap();
        // A file the backup did not bring back.
        std::fs::write(&f.b.list, "hello\ngone file\n").unwrap();
        f.log();

        let (code, out, err) = f.call(&[], false);
        assert_eq!(code, 2);
        assert!(out.contains("goes: the box deb") && out.contains("not here any more: gone") && out.contains("stays: every file of your home"), "{out}");
        assert!(err.starts_with("rang box: not confirmed"), "{err}");
        assert!(f.log().lines().all(|l| l.starts_with("podman ps ")));

        let (code, out, err) = f.call(&[], true);
        assert_eq!((code, err.as_str(), f.names().as_str()), (0, "", "box2 deb deb\n"));
        assert!(out.ends_with("the box deb is new; its commands: hello\n"), "{out}");
        assert!(own.iter().all(|p| p.symlink_metadata().is_ok()));
        assert_eq!(f.exports(), ["hello", "link", "mine"]);
        // The old box went last, after the packages were put back and the commands were asked for.
        let log = f.log();
        let at = |w: &str| log.find(w).unwrap_or_else(|| panic!("no {w} in {log}"));
        assert!(at("pull") < at("rename box1 ") && at("rename box1 ") < at("create") && at("install -- hello") < at("sync \n") && at("sync \n") < at("-L hello") && at("-L hello") < at("rm --force"), "{log}");
        assert!(log.contains("rm --force --volumes --time 2 box1\n") && log.ends_with("podman rmi old-image\n"), "{log}");
    }

    #[test]
    fn a_reset_that_fails_gives_the_old_box_and_its_commands_back() {
        let f = Fake::new("undo");
        assert_eq!(f.call(&["hello"], true).0, 0);
        f.log();
        f.fail("podman pull");
        let (code, _, err) = f.call(&[], true);
        assert!(code == 1 && err.contains("nothing was changed") && !f.log().contains("rename"), "{err}");
        let hello = std::fs::read(f.b.exports().join("hello")).unwrap();
        for step in ["podman rename", "distrobox create", "distrobox enter", "podman exec --user root --env DEBIAN_FRONTEND=noninteractive deb apt-get -y -o Dpkg::Options::=--force-confold install", "sync", "podman exec deb dpkg-query -W", "podman exec deb dpkg-query -L hello"] {
            f.fail(step);
            let (code, _, err) = f.call(&[], true);
            assert!(code == 1 && err.contains("; the old box is back, as it was"), "{step}: {err}");
            assert_eq!(f.names(), "box1 deb deb\n", "{step}");
            assert_eq!(std::fs::read(f.b.exports().join("hello")).unwrap(), hello);
        }
        // The new box is complete then, and stays; the next request removes the old one.
        f.fail("podman rm");
        let (code, _, err) = f.call(&[], true);
        assert!(code == 1 && err.contains("the new box is ready, but the container box1 cannot be removed"), "{err}");
        f.fail("");
        assert_eq!(f.call(&["hello"], true).0, 0);
        assert!(f.names().lines().count() == 1 && !f.names().contains("box1"), "{}", f.names());
    }

    thread_local! {
        /// Whether the sync of a directory fails now, in this test: its path is the argument.
        static NO_SYNC: std::cell::RefCell<Option<Box<dyn Fn(&Path) -> bool>>> = const { std::cell::RefCell::new(None) };
    }
    pub(super) fn sync_fails(open: &std::fs::File, dir: &Path) -> Synced {
        assert_eq!(open.metadata().unwrap().ino(), dir.metadata().unwrap().ino());
        match NO_SYNC.with_borrow(|f| f.as_ref().is_some_and(|f| f(dir))) {
            true => Err(format!("{}: injected", dir.display())),
            false => Ok(()),
        }
    }
    impl Fake {
        /// From now on `dir` cannot be synced while the state file has the line `line`.
        fn no_sync(&self, dir: &Path, line: &'static str) {
            let (dir, state) = (dir.to_path_buf(), self.b.state_file());
            NO_SYNC.set(Some(Box::new(move |d| d == dir && std::fs::read_to_string(&state).is_ok_and(|t| t.lines().any(|l| l == line)))));
        }
        fn state(&self) -> State {
            State::parse(&std::fs::read_to_string(self.b.state_file()).unwrap())
        }
    }

    extern "C" {
        /// Of this thread only, and with it root's right to open everything (setfsuid(2)).
        fn setfsuid(uid: u32) -> i32;
    }
    struct NotRoot;
    impl NotRoot {
        fn over(f: &Fake) -> NotRoot {
            if pkg::is_root() {
                assert!(Command::new("chown").args(["-R", "65534"]).arg(&f.dir).status().unwrap().success());
                unsafe { setfsuid(65534) };
            }
            NotRoot
        }
    }
    impl Drop for NotRoot {
        fn drop(&mut self) {
            if pkg::is_root() {
                unsafe { setfsuid(0) };
            }
        }
    }

    #[test]
    fn a_state_that_cannot_be_written_changes_nothing() {
        let f = Fake::new("closed");
        assert_eq!(f.call(&["hello"], true).0, 0);
        let both = "box1 deb.before-reset deb\nbox2 deb deb\n";
        f.put(both);
        let was = f.state();
        let script = f.b.exports().join("hello");
        let file = script.metadata().unwrap().ino();
        let _user = NotRoot::over(&f);
        for dir in [f.b.data.join("boxes"), f.b.exports()] {
            let mode = |m| std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(m)).unwrap();
            // A rename works in it, opening it does not.
            mode(0o300);
            assert!(std::fs::File::open(&dir).is_err());
            let e = f.b.commit("box2", &List::from([("tool".to_string(), false)]), &[], &was).unwrap_err();
            assert!(e.contains("Permission denied") && !e.contains("may not be"), "{e}");
            assert_eq!((f.state(), f.names().as_str()), (was.clone(), both));
            assert_eq!(script.metadata().unwrap().ino(), file, "the script was written again");
            // A whole request ends right after the yes.
            f.log();
            for words in [&["tool"][..], &[]] {
                let (code, _, err) = f.call(words, true);
                assert!(code == 1 && err.contains("Permission denied"), "{err}");
                assert!(f.log().lines().all(|l| l.starts_with("podman ps ")));
            }
            mode(0o700);
            assert_eq!((f.state(), f.exports(), f.names().as_str()), (was.clone(), vec!["hello".to_string()], both));
        }
        assert_eq!(f.b.settle(&f.b.look().unwrap()).unwrap().id, "box1");
        assert_eq!((f.names().as_str(), f.exports()), ("box1 deb deb\n", vec!["hello".to_string()]));
    }

    #[test]
    fn a_reset_whose_state_is_not_synced_stays_and_removes_no_box() {
        let f = Fake::new("unsynced");
        assert_eq!(f.call(&["hello"], true).0, 0);
        std::fs::write(&f.b.list, "tool\n").unwrap();
        f.no_sync(&f.b.data.join("boxes"), "box2");
        let both = "box1 deb.before-reset deb\nbox2 deb deb\n";
        // The reset, and then a next request while the disk is no better.
        for (words, says) in [(&[][..], "the new box is in place, with its commands, but it is not known to be safely on the disk"), (&["tool"], "; no box was removed")] {
            f.log();
            let (code, _, err) = f.call(words, true);
            assert!(code == 1 && err.contains(says) && err.contains("no box was removed") && !err.contains("is back"), "{err}");
            assert_eq!((f.names().as_str(), f.state().id.as_str(), f.exports()), (both, "box2", vec!["tool".to_string()]));
            assert_eq!(f.state().commands.into_keys().collect::<Vec<_>>(), ["tool"]);
            assert!(!f.log().contains("podman rm "));
        }
        NO_SYNC.set(None);
        assert_eq!(f.call(&["tool"], true).0, 0);
        assert_eq!((f.names().as_str(), f.exports()), ("box2 deb deb\n", vec!["tool".to_string()]));
    }

    #[test]
    fn a_package_whose_state_is_not_synced_is_installed_and_listed() {
        let f = Fake::new("unsynced-deb");
        // The first box, whose state is the only thing that is not safe: nothing is left to do,
        // and still the next request does not go on before it is.
        f.no_sync(&f.b.data.join("boxes"), "box1");
        assert_eq!(f.call(&["hello"], true).0, 1);
        assert_eq!((f.names().as_str(), f.state().id.as_str()), ("box1 deb deb\n", "box1"));
        assert!(f.b.look().unwrap().left().is_none());
        f.log();
        assert_eq!(f.call(&[], true).0, 1);
        assert!(f.log().lines().all(|l| l.starts_with("podman ps ")));
        NO_SYNC.set(None);
        assert_eq!(f.call(&["hello"], true).0, 0);
        // A file, in the box that is there.
        let deb = f.dir.join("home/x.deb");
        std::fs::write(&deb, "Package: tool\n").unwrap();
        f.no_sync(&f.b.data.join("boxes"), "/usr/bin/tool");
        let (code, _, err) = f.call(&[deb.to_str().unwrap()], true);
        assert!(code == 1 && err.contains("tool installed in the box, with the commands, but it is not known to be safely on the disk"), "{err}");
        assert_eq!(f.exports(), ["hello", "tool"]);
        assert_eq!(f.state().commands.into_keys().collect::<Vec<_>>(), ["hello", "tool"]);
        assert!(f.b.file_of("tool").is_file() && f.b.read_list().unwrap().contains_key("tool"));
        NO_SYNC.set(None);
        assert_eq!(f.call(&["hello"], true).0, 0);
        assert_eq!(f.exports(), ["hello", "tool"]);
    }

    #[test]
    fn commands_that_are_not_synced_are_put_back_before_the_state_changes() {
        let f = Fake::new("unsynced-bin");
        assert_eq!(f.call(&["hello"], true).0, 0);
        let was = f.state();
        f.put("box1 deb.before-reset deb\nbox2 deb deb\n");
        f.no_sync(&f.b.exports(), "box1");
        let list = List::from([("hello".to_string(), false), ("tool".to_string(), false)]);
        assert!(f.b.commit("box2", &list, &[], &was).unwrap_err().ends_with("injected"));
        assert_eq!((f.state(), f.exports()), (was, vec!["hello".to_string()]));
        NO_SYNC.set(None);
        assert_eq!(f.b.settle(&f.b.look().unwrap()).unwrap().id, "box1");
        assert_eq!(f.names(), "box1 deb deb\n");
    }

    /// Runs `first` once for each call of a program it makes, dead from that call on, and looks at
    /// what the next request finds and does.
    fn stopped_at_each_call(test: &str, prepare: fn(&Fake), first: &[&str]) {
        let (mut undone, mut finished) = (0, 0);
        for call in 1.. {
            assert!(call < 60, "it never ends");
            let f = Fake::new(&format!("{test}-{call}"));
            prepare(&f);
            let had_box = !f.names().is_empty();
            f.dies_at(call);
            let code = f.call(first, true).0;
            let calls = std::fs::read_to_string(f.dir.join("calls")).unwrap().lines().count();
            f.dies_at(0);
            if code == 0 && calls < call {
                assert!(!had_box || undone > 0 && finished > 0, "undone {undone}, finished {finished}");
                return;
            }
            // Without a yes the next request looks, says what is left to do, and changes nothing.
            let before = f.names();
            f.log();
            let left = f.b.look().unwrap().left();
            let (code, out, err) = f.call(&["hello"], false);
            assert!(code == 2 && err.contains("nothing was changed") && f.names() == before, "call {call}: {err}");
            assert!(f.log().lines().all(|l| l.starts_with("podman ps ")));
            assert!(left.is_none_or(|(plan, _)| out.contains(&format!("ao: plan: {plan}\n"))), "call {call}: {out}");
            // With it: the complete box, or none; never a half made one.
            let state = f.b.settle(&f.b.look().unwrap()).unwrap();
            let after = f.names();
            assert!(f.b.look().unwrap().left().is_none());
            if had_box || !after.is_empty() {
                assert_eq!(after, format!("{} deb deb\n", state.id), "call {call}, before: {before}");
                assert!(f.full(&state.id), "call {call}: {after} is not complete");
                assert_eq!(f.exports(), ["hello"]);
            }
            match left {
                Some((_, "the interrupted reset was undone")) => undone += 1,
                Some((_, "the interrupted reset was finished")) => finished += 1,
                _ => {}
            }
            assert_eq!(f.call(&["hello"], true).0, 0, "call {call}");
            assert_eq!(f.names().lines().count(), 1);
        }
    }

    #[test]
    fn a_reset_stopped_at_any_call_is_undone_or_finished_by_the_next_request() {
        stopped_at_each_call("stop-reset", |f| assert_eq!(f.call(&["hello"], true).0, 0), &[]);
    }

    #[test]
    fn a_first_request_stopped_at_any_call_leaves_no_box_that_passes_for_a_complete_one() {
        // The list of a backup: what makes the difference between a box and a complete one.
        stopped_at_each_call("stop-first", |f| write(&f.b.list, b"hello\n", 0o644).unwrap().unwrap(), &["hello"]);
    }

    #[test]
    fn a_reset_stopped_while_the_commands_were_written_is_undone_with_them() {
        let f = Fake::new("scripts");
        assert_eq!(f.call(&["hello"], true).0, 0);
        f.put("box1 deb.before-reset deb\nbox2 deb deb\n");
        std::fs::remove_file(f.b.exports().join("hello")).unwrap();
        write(&f.b.exports().join("newer"), script("newer", "/usr/bin/newer", &f.b.label).as_bytes(), 0o755).unwrap().unwrap();
        f.b.settle(&f.b.look().unwrap()).unwrap();
        assert_eq!((f.names().as_str(), f.exports()), ("box1 deb deb\n", vec!["hello".to_string()]));
        // The state file is gone, by hand: the box and its commands are taken as they are.
        std::fs::remove_file(f.b.state_file()).unwrap();
        let state = f.b.settle(&f.b.look().unwrap()).unwrap();
        assert_eq!(state, State { id: "box1".to_string(), commands: commands_in("/usr/bin/hello") });
        assert_eq!(State::parse(&state.text()), state);
        assert_eq!((f.names().as_str(), f.exports()), ("box1 deb deb\n", vec!["hello".to_string()]));
    }

    #[test]
    fn a_container_that_is_not_ours_is_never_touched() {
        for (containers, name) in [("x1 deb.before-reset\nx2 deb\n", BOX), ("x2 deb\n", BOX), ("x1 deb.before-reset\n", OLD), ("x1 deb.before-reset\nbox1 deb deb\n", OLD), ("x1 deb\nbox1 deb.before-reset deb\n", BOX), ("x1 deb other\n", BOX)] {
            let f = Fake::new("foreign-box");
            assert_eq!(f.call(&["hello"], true).0, 0);
            f.put(containers);
            f.log();
            for (words, yes) in [(&["hello"][..], false), (&["hello"], true), (&[], false), (&[], true)] {
                let (code, _, err) = f.call(words, yes);
                assert_eq!(code, 1, "{containers}");
                assert!(containers.lines().count() == 2 || err.contains(&format!("the container {name} was not made by ao, and is left alone")), "{err}");
                assert!(err.contains("was not made by ao") && err.contains("podman rename ") && err.ends_with("nothing was changed\n"), "{err}");
            }
            assert!(f.log().lines().all(|l| l.starts_with("podman ps ")));
            assert_eq!((f.names().as_str(), f.exports()), (containers, vec!["hello".to_string()]));
        }
    }

    #[test]
    fn a_foreign_file_with_the_name_of_a_command_is_left_alone() {
        // One the box never had: found when its files are known, and the new box goes again.
        let f = Fake::new("foreign");
        std::fs::create_dir_all(f.b.exports()).unwrap();
        let file = f.b.exports().join("hello");
        std::fs::write(&file, "mine").unwrap();
        std::fs::create_dir_all(f.b.list.parent().unwrap()).unwrap();
        std::fs::write(&f.b.list, "hello\n").unwrap();
        let (code, _, err) = f.call(&["tool"], true);
        assert!(code == 1 && err.contains("was not written by ao") && err.contains("the new box was removed again"), "{err}");
        assert_eq!((f.names().as_str(), std::fs::read_to_string(&file).unwrap().as_str()), ("", "mine"));
        // One that took the place of a script: found before anything starts.
        std::fs::remove_file(&file).unwrap();
        assert_eq!(f.call(&["hello"], true).0, 0);
        let there = f.names();
        std::fs::write(&file, "mine").unwrap();
        f.log();
        for words in [&["hello"][..], &[]] {
            let (code, _, err) = f.call(words, true);
            assert!(code == 1 && err.contains("move it away, and ask again; nothing was changed"), "{err}");
        }
        assert!(f.log().lines().all(|l| l.starts_with("podman ps ")));
        assert_eq!((f.names(), std::fs::read_to_string(&file).unwrap().as_str()), (there, "mine"));
    }

    #[test]
    fn a_box_that_does_not_answer_is_no_package_without_commands() {
        let f = Fake::new("query");
        assert_eq!(f.call(&["hello"], true).0, 0);
        for step in ["podman exec deb dpkg-query -L hello", "podman exec deb dpkg-query -W"] {
            f.fail(step);
            let (code, out, err) = f.call(&["hello"], true);
            assert!(code == 1 && err.contains("dpkg-query failed") && !out.contains("no command came with it"), "{step}: {out}{err}");
            let (code, _, _) = f.call(&["tool"], true);
            assert_eq!((code, f.exports(), f.b.read_list().unwrap().len()), (1, vec!["hello".to_string()], 1), "{step}");
        }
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
        // /etc/profile reads the files in the order of their names, and each adds to the end of
        // the PATH: ours is the last of those the installer writes.
        let profiles = installer.split("/etc/profile.d/").skip(1).filter_map(|s| s.split_once(".sh")).map(|(n, _)| n);
        let mut names: Vec<&str> = profiles.filter(|n| n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')).collect();
        names.sort();
        assert!(names.contains(&"mise") && names.last() == Some(&"zz-boxes"), "{names:?}");
        let rules = include_str!("../data/backup.rules");
        for p in [b.box_home().parent().unwrap().to_path_buf(), b.exports().parent().unwrap().to_path_buf()] {
            assert!(rules.lines().any(|l| l == format!("exclude /home/*/{}", rel(p.clone()))), "{}", p.display());
        }
        assert!(!rules.contains(".config"));
    }
}
